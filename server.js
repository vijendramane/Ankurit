/*
 * Ankurit server — serves the web app, forwards AI requests to Gemini (or any
 * OpenAI-compatible API such as Groq) so your API key stays on the server, and
 * collects farm news (Agrowon first) into one feed.
 * Requires Node.js 18 or newer. No npm packages needed.
 */
'use strict';
const http = require('http');
const fs = require('fs');
const path = require('path');

/* ---------- config (.env) ---------- */
function loadEnv(file){
  try{
    fs.readFileSync(file, 'utf8').split(/\r?\n/).forEach(function(line){
      const m = line.match(/^\s*([A-Z0-9_]+)\s*=\s*(.*)\s*$/);
      if(!m || line.trim().startsWith('#')) return;
      let v = m[2].trim();
      if(/^["']/.test(v)) v = v.replace(/^(["'])(.*)\1.*$/, '$2');   /* "quoted value" */
      else v = v.replace(/\s+#.*$/, '').trim();                     /* value   # comment */
      if(process.env[m[1]] === undefined) process.env[m[1]] = v;
    });
  }catch(e){ /* no .env file: fine */ }
}
loadEnv(path.join(__dirname, '.env'));

const PORT = parseInt(process.env.PORT || '3000', 10);
/* One or more Gemini keys: GEMINI_API_KEY=key1,key2   and/or GEMINI_API_KEY_2 … GEMINI_API_KEY_5 */
function splitKeys(v){ return String(v || '').split(/[,\s]+/).map(function(k){ return k.trim().replace(/^["']|["']$/g, ''); }).filter(function(k){ return k.length > 10; }); }
const GEMINI_KEYS = Array.from(new Set(splitKeys(process.env.GEMINI_API_KEY).concat(splitKeys(process.env.GEMINI_API_KEY_2), splitKeys(process.env.GEMINI_API_KEY_3), splitKeys(process.env.GEMINI_API_KEY_4), splitKeys(process.env.GEMINI_API_KEY_5))));
const GEMINI_KEY = GEMINI_KEYS[0] || '';
const GEMINI_BASE = (process.env.GEMINI_BASE_URL || 'https://generativelanguage.googleapis.com').replace(/\/$/, '');
/* AI settings shared with the Rust server: lib/ai-config.json (AI_CONFIG_FILE=/path uses another copy). */
const AICONF = (function(){
  const bundled = require('./lib/ai-config.json');
  const f = (process.env.AI_CONFIG_FILE || '').trim();
  if(f){ try{ return JSON.parse(fs.readFileSync(f, 'utf8')); }catch(e){ console.warn('[ankurit] AI_CONFIG_FILE could not be used (' + e.message + ') — using lib/ai-config.json.'); } }
  return bundled;
})();
const AIG = AICONF.gemini, AIB = AICONF.backups;
const RE_FAMILY = new RegExp(AIG.family_pattern), RE_SKIP = new RegExp(AIG.skip_pattern), RE_LEGACY = new RegExp(AIG.legacy_pattern), RE_NO_SAMPLING = new RegExp(AIB.no_sampling_pattern);
function backupDefault(name){ return AIB[name] || {}; }
/* Free backup AI services (used when every Gemini key/model is busy or out of quota). Several keys per service allowed: KEY1,KEY2 */
const BACKUPS = [];
function addBackup(name, keys, base, model, vision){
  splitKeys(keys).forEach(function(k, i){ if(model) BACKUPS.push({name: name + (i ? ' #' + (i + 1) : ''), service: name, key: k, base: String(base).replace(/\/$/, ''), model: model.trim(), vision: (vision || '').trim()}); });
}
[['Groq', 'GROQ'], ['Mistral', 'MISTRAL'], ['OpenRouter', 'OPENROUTER']].forEach(function(x){
  const d = backupDefault(x[0]), env = function(k){ return (process.env[x[1] + '_' + k] || '').trim(); };
  addBackup(x[0], env('API_KEY'), env('BASE_URL') || d.base, env('MODEL') || d.model || '', env('VISION_MODEL') || d.vision_model || '');
});
const CUSTOM_MODEL = (process.env.OPENAI_MODEL || '').trim() || backupDefault('Custom').model || '';
const CUSTOM_VISION = /^(1|true|yes)$/i.test(process.env.OPENAI_VISION || '') ? ((process.env.OPENAI_VISION_MODEL || '').trim() || CUSTOM_MODEL) : '';
addBackup('Custom', process.env.OPENAI_API_KEY, (process.env.OPENAI_BASE_URL || '').trim() || backupDefault('Custom').base || '', CUSTOM_MODEL, CUSTOM_VISION);
const ANY_AI = GEMINI_KEYS.length > 0 || BACKUPS.length > 0;
let WEB_SEARCH = /^(1|true|yes)$/i.test(process.env.AI_WEB_SEARCH || '');
const RATE_PER_MIN = parseInt(process.env.RATE_LIMIT_PER_MIN || '30', 10);
const PUBLIC_DIR = path.join(__dirname, 'public');
/* On Vercel each request runs in a short-lived function: no background work after
   the reply, read-only disk (except /tmp) and a shared CDN cache in front. */
const ON_VERCEL = !!process.env.VERCEL;

/* ---------- helpers ---------- */
function sendJSON(res, code, obj, cache){ if(res.headersSent) return; res.writeHead(code, Object.assign({'Content-Type': 'application/json; charset=utf-8', 'Cache-Control': cache || 'no-store'}, SEC_HEADERS)); res.end(JSON.stringify(obj)); }
function readBody(req, limit){
  if(req.body !== undefined && req.body !== null && typeof req.body !== 'function'){
    const b = typeof req.body === 'string' ? req.body : (Buffer.isBuffer(req.body) ? req.body.toString('utf8') : JSON.stringify(req.body));
    return b.length > limit ? Promise.reject(Object.assign(new Error('Request too large'), {status: 413})) : Promise.resolve(b);
  }
  return new Promise(function(resolve, reject){
    let size = 0; const chunks = [];
    req.on('data', function(c){ size += c.length; if(size > limit){ reject(Object.assign(new Error('Request too large'), {status: 413})); req.destroy(); } else chunks.push(c); });
    req.on('end', function(){ resolve(Buffer.concat(chunks).toString('utf8')); });
    req.on('error', reject);
  });
}
const hits = new Map();
function rateOk(ip, bucket, perMin){
  const key = bucket + '|' + ip, now = Date.now(), list = (hits.get(key) || []).filter(function(t){ return now - t < 60000; });
  if(list.length >= perMin){ hits.set(key, list); return false; }
  list.push(now); hits.set(key, list); return true;
}
setInterval(function(){ const now = Date.now(); hits.forEach(function(v, k){ if(!v.some(function(t){ return now - t < 60000; })) hits.delete(k); }); }, 120000).unref();
function clientIp(req){ const h = req.headers; return String(h['x-vercel-forwarded-for'] || h['x-real-ip'] || h['x-forwarded-for'] || (req.socket && req.socket.remoteAddress) || '').split(',')[0].trim().slice(0, 64); }
/* Only this site (and ALLOWED_ORIGINS, comma separated) may call the AI / schemes endpoints from a browser —
   stops other websites from using your AI quota through visitors' browsers. */
const ALLOWED_ORIGINS = String(process.env.ALLOWED_ORIGINS || '').split(',').map(function(x){ return x.trim().replace(/\/$/, ''); }).filter(Boolean);
function originOk(req){
  const o = req.headers.origin; if(!o) return true;
  try{ const u = new URL(o), host = String(req.headers['x-forwarded-host'] || req.headers.host || '').split(',')[0].trim(); if(u.host === host) return true; }catch(e){ return false; }
  return ALLOWED_ORIGINS.indexOf(o.replace(/\/$/, '')) > -1;
}
const SEC_HEADERS = {'X-Content-Type-Options': 'nosniff', 'Referrer-Policy': 'strict-origin-when-cross-origin', 'X-Frame-Options': 'SAMEORIGIN', 'Permissions-Policy': 'camera=(self), microphone=(self), geolocation=(self), interest-cohort=()'};
/* Limits per phone (anonymous random app id) AND a much higher limit per IP address — mobile networks in India put
   thousands of phones behind one IP, so a per-IP-only limit would block real farmers at busy times. */
function clientId(req){ return String(req.headers['x-ankurit-client'] || '').replace(/[^a-z0-9-]/gi, '').slice(0, 40); }
/* Requests per minute for each feature (per phone, per network address). LIMIT_<NAME>=phone/address changes one,
   e.g. LIMIT_MANDI=60/2000. Same names and defaults as the Rust server (src/config.rs). */
const uint = function(x){ x = String(x == null ? '' : x).trim(); return /^\d+$/.test(x) ? parseInt(x, 10) : NaN; };
const LIMITS = (function(){
  const d = {mandi: [40, 1500], weather: [30, 1500], geo: [20, 400], article: [30, 1000], check: [12, 600], prices: [12, 600], schemes: [8, 200]};
  Object.keys(d).forEach(function(k){
    const v = String(process.env['LIMIT_' + k.toUpperCase()] || '').split('/').map(uint);
    const p = v[0] > 0 ? v[0] : d[k][0], i = v[1] > 0 ? v[1] : d[k][1];
    d[k] = [p, Math.max(i, p)];
  });
  return d;
})();
/* Seconds the online price search may take (PRICE_SEARCH_SEC, 10–110, default 48). */
const PRICE_SEARCH_MS = Math.min(110, Math.max(10, isNaN(uint(process.env.PRICE_SEARCH_SEC || '48')) ? 48 : uint(process.env.PRICE_SEARCH_SEC || '48'))) * 1000;
function lim(req, bucket, name){ return limitOk(req, bucket, LIMITS[name][0], LIMITS[name][1]); }
function limitOk(req, bucket, perPhone, perIp){
  const ip = clientIp(req), cid = clientId(req);
  if(!rateOk(ip, bucket + ':ip', perIp)) return false;
  return rateOk(ip + '|' + (cid || 'anon'), bucket, cid ? perPhone : Math.max(perPhone, Math.round(perIp / 10)));
}
const sleep = function(ms){ return new Promise(function(r){ setTimeout(r, ms); }); };

/* Merge consecutive turns with the same role (Gemini expects alternating roles). */
function normalise(messages){
  const out = [];
  (Array.isArray(messages) ? messages : []).forEach(function(m){
    const role = m && m.role === 'assistant' ? 'assistant' : 'user';
    const content = String((m && m.content) || '').slice(0, 60000);
    if(!content) return;
    if(out.length && out[out.length - 1].role === role) out[out.length - 1].content += '\n\n' + content;
    else out.push({role: role, content: content});
  });
  while(out.length && out[0].role !== 'user') out.shift();
  while(out.length && out[out.length - 1].role !== 'user') out.pop();   /* newer models refuse a request ending with a model turn */
  return out;
}

/* ---------- AI settings per kind of request (lib/ai-config.json) ---------- */
const TASKS = AICONF.tasks;
const TASK_NAMES = ['chat', 'guide', 'json', 'vision', 'short'];
function taskOf(body){ return TASK_NAMES.indexOf(body.task) > -1 ? body.task : (body.images && body.images.length ? 'vision' : (body.json ? 'json' : 'chat')); }
const LEVELS = ['minimal', 'low', 'medium', 'high'];
function capLevel(level, cap){ const r = function(l){ const i = LEVELS.indexOf(l); return i < 0 ? 2 : i; }; return r(level) <= r(cap) ? level : cap; }
/* Gemini 3 and newer: a thinking level, no sampling settings (ignored there; future models refuse them).
   Gemini 2.x: temperature, top_p and a thinking budget (not for Lite). */
function generationConfig(model, task, json, schema, noThinking){
  const t = TASKS[task] || TASKS.chat, lite = /lite/.test(model), cfg = {maxOutputTokens: t.max_output_tokens};
  if(RE_LEGACY.test(model)){
    cfg.temperature = t.temperature; cfg.topP = t.top_p;
    if(!noThinking && !lite) cfg.thinkingConfig = {thinkingBudget: t.thinking_budget};
  }else if(!noThinking) cfg.thinkingConfig = {thinkingLevel: lite ? capLevel(t.thinking_level, AIG.lite_max_thinking) : t.thinking_level};
  if(json){ cfg.responseMimeType = 'application/json'; if(schema) cfg.responseJsonSchema = schema; }
  return cfg;
}
/* Wait for the first words: the task's time (+15 s to upload photos), never less than AI_TIMEOUT_SEC (it can only make waits longer). */
function firstByteMs(task, images){
  const photos = images ? 15000 : 0;
  return Math.max((TASKS[task] || TASKS.chat).first_byte_sec * 1000 + (task === 'vision' ? 0 : photos), AI_TIMEOUT_MS + photos);
}
/* Choose and order Gemini models from the names the key can use: aliases first, newest numbered Flash, then Lite. */
function orderModels(names){
  const fa = [], la = [], full = [], lite = [];
  names.forEach(function(n){
    if(RE_SKIP.test(n)) return;
    const m = n.match(RE_FAMILY); if(!m) return;
    const isLite = !!m[2], v = m[1] != null ? parseFloat(m[1]) : null;
    if(v == null) (isLite ? la : fa).push(n); else (isLite ? lite : full).push([v, n]);
  });
  const byCfg = function(a, b){ const ia = AIG.aliases.indexOf(a), ib = AIG.aliases.indexOf(b); return (ia < 0 ? 1e9 : ia) - (ib < 0 ? 1e9 : ib); };
  fa.sort(byCfg); la.sort(byCfg);
  const desc = function(a, b){ return b[0] - a[0]; };
  full.sort(desc); lite.sort(desc);
  const fl = fa.concat(full.map(function(x){ return x[1]; })), ll = la.concat(lite.map(function(x){ return x[1]; }));
  const max = Math.max(1, AIG.max_models), liteSlots = Math.min(ll.length, 2, max - 1), fullSlots = Math.max(1, max - liteSlots);
  let out = fl.slice(0, fullSlots).concat(ll.slice(0, liteSlots));
  if(!out.length) out = names.filter(function(n){ return /flash/.test(n) && !RE_SKIP.test(n); }).slice(0, max);
  return out;
}

/* ---------- Gemini ----------
   Several free Flash models are tried in order. If one is overloaded (503),
   rate-limited (429), wrong (400/404) or too slow, the next one answers.
   A model that was busy is rested for 2 minutes. */
/* Accept "gemini-2.5-flash", "models/gemini-2.5-flash", " gemini-2.5-flash  # note" … */
function cleanModel(v){
  v = String(v || '').trim().replace(/^["']|["']$/g, '').replace(/^models\//i, '').split(/\s/)[0];
  return /^[a-z0-9][a-z0-9.\-]*$/i.test(v) ? v : '';
}
const ENV_MODEL = cleanModel(process.env.GEMINI_MODEL);
if((process.env.GEMINI_MODEL || '').trim() && !ENV_MODEL) console.warn('[ankurit] GEMINI_MODEL in .env is not a valid model name ("' + process.env.GEMINI_MODEL + '") — ignoring it and choosing a model automatically.');
const ENV_MODELS = String(process.env.GEMINI_MODELS || '').split(',').map(cleanModel).filter(Boolean);   /* your own model order */
const AI_TIMEOUT_MS = (parseInt(process.env.AI_TIMEOUT_SEC || '0', 10) || 0) * 1000;   /* shortest wait for any task (0 = per-task times only) */
const IDLE_MS = 30000;                                                            /* …or that stops in the middle */
let geminiModels = null, geminiModel = ENV_MODEL || AIG.fallback_models[0];
const resting = new Map();          /* model → time until which we skip it */
const badModels = new Set();        /* names that do not exist for this key */
async function listGeminiModels(){
  if(geminiModels) return geminiModels;
  let names = [];
  try{
    const r = await fetch(GEMINI_BASE + '/v1beta/models?pageSize=1000', {headers: {'x-goog-api-key': GEMINI_KEY}, signal: AbortSignal.timeout(10000)});
    const j = await r.json();
    names = (j.models || []).filter(function(m){ return (m.supportedGenerationMethods || []).indexOf('generateContent') > -1; }).map(function(m){ return String(m.name).replace(/^models\//, ''); });
  }catch(e){ console.warn('[ankurit] Could not list Gemini models:', e.message); }
  let list = names.length ? orderModels(names) : AIG.fallback_models.slice();
  if(ENV_MODELS.length) list = ENV_MODELS.slice();
  if(ENV_MODEL) list = [ENV_MODEL].concat(list.filter(function(n){ return n !== ENV_MODEL; }));
  if(!list.length) list = AIG.fallback_models.slice();
  if(names.length) geminiModels = list;   /* keep trying to list next time if listing failed */
  return list;
}
async function pickGeminiModel(){ const l = await listGeminiModels(); return l[0]; }
const badKeys = new Set(), keyRest = new Map();   /* key|model → time */
function keyTag(k){ return 'key #' + (GEMINI_KEYS.indexOf(k) + 1); }
async function streamGemini(model, body, onDelta, useTools, noThinking, key, noSchema){
  key = key || GEMINI_KEY;
  const msgs = normalise(body.messages);
  const contents = msgs.map(function(m){ return {role: m.role === 'assistant' ? 'model' : 'user', parts: [{text: m.content}]}; });
  if(body.images && body.images.length && contents.length){
    const last = contents[contents.length - 1];
    body.images.slice(0, 3).forEach(function(im){ last.parts.push({inline_data: {mime_type: String(im.mime || 'image/jpeg'), data: String(im.data || '')}}); });
  }
  const task = taskOf(body), schema = (noSchema || useTools) ? null : (body.schema || null);
  const payload = {contents: contents, generationConfig: generationConfig(model, task, !!body.json, schema, noThinking)};
  if(body.system) payload.systemInstruction = {parts: [{text: String(body.system).slice(0, 20000)}]};
  if(useTools) payload.tools = [{google_search: {}}];

  const ac = new AbortController(); let timer = null, timedOut = false;
  const arm = function(ms){ clearTimeout(timer); timer = setTimeout(function(){ timedOut = true; ac.abort(); }, ms); };
  arm(firstByteMs(task, !!(body.images && body.images.length)));
  try{
    const r = await fetch(GEMINI_BASE + '/v1beta/models/' + model + ':streamGenerateContent?alt=sse', {
      method: 'POST', headers: {'Content-Type': 'application/json', 'x-goog-api-key': key}, body: JSON.stringify(payload), signal: ac.signal
    });
    if(!r.ok){
      const t = await r.text().catch(function(){ return ''; });
      const err = upstreamError('gemini', r.status, t, model + (GEMINI_KEYS.length > 1 ? ', ' + keyTag(key) : ''));
      if(r.status === 404 || (r.status === 400 && /model/i.test(t) && !/API key|thinking/i.test(t))) err.badModel = true;
      if(r.status === 400 && /thinking/i.test(t)) err.noThinking = true;
      if(r.status === 400 && schema && /schema/i.test(t)){ err.badSchema = true; err.badModel = false; }
      throw err;
    }
    let got = false;
    await readSSE(r.body, function(data){
      const j = JSON.parse(data);
      if(j.error) throw upstreamError('gemini', j.error.code || 500, JSON.stringify(j.error), model);
      const parts = (((j.candidates || [])[0] || {}).content || {}).parts || [];
      parts.forEach(function(p){ if(p.text && !p.thought){ if(!got){ got = true; } onDelta(p.text); } });
      arm(IDLE_MS);
    });
  }catch(e){
    if(timedOut){ const err = Object.assign(new Error('gemini model ' + model + ' was too slow'), {code: 'busy', status: 504, timeout: true}); console.warn('[ankurit]', err.message); throw err; }
    throw e;
  }finally{ clearTimeout(timer); }
}
async function geminiProvider(body, onDelta, state){
  const tools = WEB_SEARCH && taskOf(body) === 'chat' && !body.json;
  const all = (await listGeminiModels()).filter(function(m){ return !badModels.has(m); });
  const now = Date.now();
  let order = all.filter(function(m){ return !(resting.get(m) > now); }).concat(all.filter(function(m){ return resting.get(m) > now; }));
  if(taskOf(body) === 'short'){ const lite = order.filter(function(m){ return /lite/.test(m); }); order = lite.concat(order.filter(function(m){ return lite.indexOf(m) < 0; })); }   /* quick answers: fastest model first */
  let lastErr = null;
  state.t0 = state.t0 || Date.now();
  for(const model of order){
    const keys = GEMINI_KEYS.filter(function(k){ return !badKeys.has(k); });
    const fresh = keys.filter(function(k){ return !(keyRest.get(k + '|' + model) > Date.now()); });
    for(const key of (fresh.length ? fresh : keys)){
      if(state.closed) return;
      if(Date.now() - state.t0 > AIG.give_up_sec * 1000) throw lastErr || new Error('AI took too long');
      try{
        await streamGemini(model, body, onDelta, tools, state.noThinking, key, state.noSchema);
        if(geminiModel !== model){ geminiModel = model; console.log('[ankurit] Answered by Gemini model:', model); }
        state.model = model + (GEMINI_KEYS.length > 1 ? ' (' + keyTag(key) + ')' : '');
        return;
      }catch(e){
        lastErr = e;
        if(state.sent > 0) throw e;                                  /* never mix two half answers */
        if(e.noThinking && !state.noThinking){ state.noThinking = true; try{ await streamGemini(model, body, onDelta, tools, true, key, state.noSchema); state.model = model; return; }catch(e2){ lastErr = e = e2; } }
        if(e.badSchema && !state.noSchema && !state.sent){ state.noSchema = true; console.warn('[ankurit] ' + model + ' refused the answer schema — using plain JSON.'); try{ await streamGemini(model, body, onDelta, tools, state.noThinking, key, true); state.model = model; return; }catch(e2){ lastErr = e = e2; } }
        if(tools && e.status === 400 && !e.badModel && !/API key/i.test(e.raw || '')){ console.warn('[ankurit] Web search not available for this model/key — turning it off.'); WEB_SEARCH = false; return geminiProvider(body, onDelta, state); }
        if(e.code === 'not_granted'){ badKeys.add(key); console.warn('[ankurit] Gemini ' + keyTag(key) + ' is not valid — skipping it.'); continue; }
        if(e.code === 'rate_limited'){ keyRest.set(key + '|' + model, Date.now() + (/per ?day|PerDay|daily/i.test(e.raw || '') ? 3 * 3600000 : 60000)); continue; }   /* quota of this key → next key */
        if(e.badModel){ badModels.add(model); break; }
        if(e.code === 'busy'){ resting.set(model, Date.now() + 120000); break; }                  /* model overloaded → next model */
        throw e;
      }
    }
  }
  if(!GEMINI_KEYS.some(function(k){ return !badKeys.has(k); })) throw Object.assign(new Error('All Gemini API keys are invalid'), {code: 'not_granted'});
  throw lastErr || new Error('No Gemini model available');
}

/* ---------- OpenAI-compatible (Groq, OpenRouter, OpenAI…) ---------- */
const badBackups = new Map();   /* name|model → time until which this backup is skipped */
const RE_GONE_MODEL = /decommission|deprecat|no longer (supported|available)|not (found|exist|available|supported)|does not exist|unknown model|invalid model|model_not_found/i;
function backupModelBad(bk, model){ return badBackups.get(bk.name + '|' + model) > Date.now(); }
/* The model a backup should use now: its configured model or, once that one was refused as retired / unknown, the current
   default from lib/ai-config.json (only on the same service). '' = skip this backup for a while. */
function backupModel(bk, images){
  const configured = images ? bk.vision : bk.model;
  if(!configured) return '';
  if(!backupModelBad(bk, configured)) return configured;
  const d = backupDefault(bk.service), fallback = (images ? d.vision_model : d.model) || '';
  const same = String(bk.base).replace(/\/+$/, '') === String(d.base || '').replace(/\/+$/, '');
  return same && fallback && fallback !== configured && !backupModelBad(bk, fallback) ? fallback : '';
}
function backupResting(bk, images){ return !backupModel(bk, images); }
/* One backup service: its model, or the current default model when the saved one turns out to be retired. */
async function openaiProvider(body, onDelta, state, bk){
  const hasImg = !!(body.images && body.images.length);
  let last = null;
  for(let i = 0; i < 2; i++){
    const model = backupModel(bk, hasImg);
    if(!model) break;
    try{ return await openaiOnce(body, onDelta, state, bk, model); }
    catch(e){ if(!e.badModel) throw e; last = e; }   /* marked as retired inside: the next round takes the default model */
  }
  throw last || Object.assign(new Error(bk.name + ' has no usable model right now'), {code: 'busy'});
}
async function openaiOnce(body, onDelta, state, bk, model){
  const hasImg = body.images && body.images.length;
  const msgs = normalise(body.messages).map(function(m){ return {role: m.role, content: m.content}; });
  if(hasImg && msgs.length){
    const last = msgs[msgs.length - 1];
    last.content = [{type: 'text', text: last.content}].concat(body.images.slice(0, 3).map(function(im){ return {type: 'image_url', image_url: {url: 'data:' + (im.mime || 'image/jpeg') + ';base64,' + im.data}}; }));
  }
  if(body.system) msgs.unshift({role: 'system', content: String(body.system).slice(0, 20000)});
  const task = taskOf(body), cfg = TASKS[task];
  const payload = {model: model, messages: msgs, max_tokens: Math.min(cfg.max_output_tokens, AIB.max_tokens || 8000), stream: true};
  if(!RE_NO_SAMPLING.test(model)){ payload.temperature = cfg.temperature; payload.top_p = cfg.top_p; }   /* reasoning models choose their own */
  if(body.json) payload.response_format = {type: 'json_object'};
  const ac = new AbortController(); let timer = null, timedOut = false;
  const arm = function(ms){ clearTimeout(timer); timer = setTimeout(function(){ timedOut = true; ac.abort(); }, ms); };
  arm(firstByteMs(task, !!hasImg));
  try{
    const r = await fetch(bk.base + '/chat/completions', {method: 'POST', headers: {'Content-Type': 'application/json', 'Authorization': 'Bearer ' + bk.key, 'HTTP-Referer': 'https://ankurit.app', 'X-Title': 'Ankurit'}, body: JSON.stringify(payload), signal: ac.signal});
    if(!r.ok){
      const t = await r.text().catch(function(){ return ''; });
      const err = upstreamError(bk.name, r.status, t, model);
      /* a retired or unknown model: skip this backup for a while instead of trying it on every question */
      if(r.status === 404 || (r.status === 400 && RE_GONE_MODEL.test(t) && !/API key|API_KEY|api_key|PERMISSION_DENIED/i.test(t))){
        err.badModel = true; badBackups.set(bk.name + '|' + model, Date.now() + (AIB.bad_model_minutes || 60) * 60000);
        console.warn('[ankurit] ' + bk.name + ' model "' + model + '" is not available (retired or unknown) — update it in your settings; defaults are in lib/ai-config.json.');
      }
      throw err;
    }
    await readSSE(r.body, function(data){
      if(data === '[DONE]') return;
      const j = JSON.parse(data);
      if(j.error) throw upstreamError(bk.name, j.error.code || 500, JSON.stringify(j.error), model);
      const d = (((j.choices || [])[0] || {}).delta || {}).content;
      if(d) onDelta(typeof d === 'string' ? d : (Array.isArray(d) ? d.map(function(x){ return x.text || ''; }).join('') : ''));
      arm(IDLE_MS);
    });
    if(state) state.model = bk.name + ' (' + model + ')';
  }catch(e){
    if(timedOut) throw Object.assign(new Error(bk.name + ' was too slow'), {code: 'busy'});
    throw e;
  }finally{ clearTimeout(timer); }
}

async function readSSE(stream, onData){
  const reader = stream.getReader(), dec = new TextDecoder(); let buf = '';
  for(;;){
    const r = await reader.read(); if(r.done) break;
    buf += dec.decode(r.value, {stream: true}).replace(/\r\n/g, '\n');
    let i;
    while((i = buf.indexOf('\n\n')) > -1){
      const ev = buf.slice(0, i); buf = buf.slice(i + 2);
      const data = ev.split('\n').filter(function(l){ return l.indexOf('data:') === 0; }).map(function(l){ return l.slice(5).trim(); }).join('');
      if(data) onData(data);
    }
  }
}
function upstreamError(provider, status, text, model){
  if(model) provider = provider + ' (' + model + ')';
  let code = 'upstream_error', msg = provider + ' error ' + status;
  if(status === 429 || /RESOURCE_EXHAUSTED|quota/i.test(text)) { code = 'rate_limited'; msg = provider + ': free limit reached.'; }
  else if((status === 400 || status === 403) && /API key|API_KEY|api_key|PERMISSION_DENIED/i.test(text)) { code = 'not_granted'; msg = 'The ' + provider + ' API key is not valid.'; }
  else if(status === 401 || status === 403) { code = 'not_granted'; msg = 'The ' + provider + ' API key was rejected.'; }
  else if(status === 404) { msg = provider + ': model not found.'; }
  else if(status === 503 || status === 500) { code = 'busy'; msg = provider + ' is busy right now.'; }
  console.warn('[ankurit]', msg, String(text).replace(/\s+/g, ' ').slice(0, 160));
  return Object.assign(new Error(msg), {code: code, status: status, raw: String(text).slice(0, 600)});
}

/* ---------- /api/ai ---------- */
const aiCache = new Map(), AI_CACHE_MS = 6 * 3600000;
const FAST_CHAT = /^groq$/i.test((process.env.AI_FAST || '').trim());
function aiCacheKey(body){
  const t = taskOf(body); if(t === 'chat' && body.messages.length > 1) return '';   /* follow-up chat depends on the conversation */
  return require('crypto').createHash('sha1').update(JSON.stringify([t, body.system || '', body.messages, !!body.json, body.schema || null])).digest('hex');
}
async function handleAI(req, res){
  if(!originOk(req)) return sendJSON(res, 403, {code: 'forbidden'});
  if(!limitOk(req, 'ai', RATE_PER_MIN, RATE_PER_MIN * 25)) return sendJSON(res, 429, {code: 'rate_limited'});
  if(!ANY_AI) return sendJSON(res, 503, {code: 'not_granted'});
  let body;
  try{ body = JSON.parse(await readBody(req, 12 * 1024 * 1024)); }catch(e){ return sendJSON(res, e.status === 413 ? 413 : 400, {code: e.status === 413 ? 'too_large' : 'invalid_request'}); }
  if(!body || typeof body !== 'object' || !Array.isArray(body.messages) || !body.messages.length) return sendJSON(res, 400, {code: 'invalid_request'});
  /* shape and size limits — the app never needs more than this */
  const okMsg = function(m){ return m && (m.role === 'user' || m.role === 'assistant') && typeof m.content === 'string' && m.content.length <= 24000; };
  if(body.messages.length > 40 || !body.messages.every(okMsg) || (body.system != null && (typeof body.system !== 'string' || body.system.length > 24000))) return sendJSON(res, 400, {code: 'invalid_request'});
  if(body.images != null && (!Array.isArray(body.images) || body.images.length > 3 || !body.images.every(function(im){ return im && typeof im.data === 'string' && im.data.length <= 9 * 1024 * 1024 && /^image\/(jpeg|png|webp|heic|heif)$/i.test(String(im.mime || '')); }))) return sendJSON(res, 400, {code: 'image_rejected'});
  /* optional JSON Schema for the answer (Gemini structured output; other services get plain JSON mode) */
  if(body.schema != null && (typeof body.schema !== 'object' || Array.isArray(body.schema) || JSON.stringify(body.schema).length > 20000)) return sendJSON(res, 400, {code: 'invalid_request'});
  if(body.schema) body.json = true;
  const hasImages = Array.isArray(body.images) && body.images.length > 0;

  res.writeHead(200, {'Content-Type': 'text/event-stream; charset=utf-8', 'Cache-Control': 'no-store', 'Connection': 'keep-alive', 'X-Accel-Buffering': 'no'});
  const state = {sent: 0, closed: false};
  res.on('close', function(){ state.closed = true; });
  let onDelta = function(t){ if(state.closed) return; state.sent += t.length; res.write('data: ' + JSON.stringify({delta: t}) + '\n\n'); };

  /* identical question asked again (same text, language, task) → answer instantly from memory */
  const ckey = hasImages ? '' : aiCacheKey(body), hit = ckey && aiCache.get(ckey);
  if(hit && Date.now() - hit.at < AI_CACHE_MS){ onDelta(hit.text); res.end(); return; }
  if(ckey){ const orig = onDelta; state.all = ''; onDelta = function(t){ state.all += t; orig(t); }; }
  const order = [];
  const backups = BACKUPS.filter(function(bk){ return (!hasImages || bk.vision) && !backupResting(bk, hasImages); }).map(function(bk){ return function(b, d, st){ return openaiProvider(b, d, st, bk); }; });
  /* quick answers (news in simple words, short replies) and — if AI_FAST=groq — chat go to Groq first: it starts answering in under a second */
  const fastFirst = !hasImages && BACKUPS.length && BACKUPS[0].name === 'Groq' && (taskOf(body) === 'short' || (FAST_CHAT && taskOf(body) === 'chat'));
  if(fastFirst) order.push(backups.shift());
  if(GEMINI_KEYS.length) order.push(geminiProvider);
  backups.forEach(function(f){ order.push(f); });
  let lastErr = null;
  outer:
  for(const fn of order){
    for(let attempt = 0; attempt < 2; attempt++){
      try{ await fn(body, onDelta, state); lastErr = null; break outer; }
      catch(e){
        lastErr = e;
        if(state.sent > 0 || state.closed) break outer;           /* never mix two half answers */
        if(e.code === 'busy' && attempt === 0 && order.length === 1){ await sleep(2500); continue; } /* only Gemini configured: wait and try once more */
        break;                                                     /* try the next provider */
      }
    }
  }
  if(!lastErr && ckey && state.all && state.all.length > 20){ aiCache.set(ckey, {at: Date.now(), text: state.all}); if(aiCache.size > 300) aiCache.delete(aiCache.keys().next().value); }
  if(lastErr){ console.warn('[ankurit] AI failed:', lastErr.code || '', lastErr.message); }
  if(lastErr && !state.closed) res.write('data: ' + JSON.stringify({error: {code: ['busy', 'rate_limited', 'not_granted', 'image_rejected', 'images_unavailable'].indexOf(lastErr.code) > -1 ? lastErr.code : 'upstream_error'}}) + '\n\n');
  if(!state.closed) res.end();
}

/* =====================================================================
   FARM NEWS — Agrowon first, plus other trusted farm news sources.
   Sources can be changed with NEWS_FEEDS in .env (JSON array).
   ===================================================================== */
const NEWS_TTL = Math.max(5, parseInt(process.env.NEWS_REFRESH_MIN || '15', 10)) * 60000;
const UA = 'Mozilla/5.0 (compatible; AnkuritNews/2.0; +https://github.com/)';
function gnews(q, lang){
  const m = {mr: ['mr', 'IN:mr'], hi: ['hi', 'IN:hi'], en: ['en-IN', 'IN:en']}[lang] || ['en-IN', 'IN:en'];
  return 'https://news.google.com/rss/search?q=' + encodeURIComponent(q + ' when:7d') + '&hl=' + m[0] + '&gl=IN&ceid=' + m[1];
}
const DEFAULT_FEEDS = [
  {id: 'agrowon', name: 'Agrowon', lang: 'mr', type: 'quintype', base: 'https://agrowon.esakal.com', max: 80},
  {id: 'agrowon-gn', name: 'Agrowon', lang: 'mr', type: 'rss', url: gnews('site:agrowon.esakal.com', 'mr'), onlyIfEmpty: 'agrowon', max: 60},
  {id: 'thehindu', name: 'The Hindu', lang: 'en', type: 'rss', url: 'https://www.thehindu.com/sci-tech/agriculture/feeder/default.rss', max: 15},
  {id: 'kj-hi', name: 'Krishi Jagran', lang: 'hi', type: 'rss', url: gnews('site:hindi.krishijagran.com', 'hi'), max: 15},
  {id: 'kj-en', name: 'Krishi Jagran', lang: 'en', type: 'rss', url: gnews('site:krishijagran.com', 'en'), max: 12},
  {id: 'gn-mr', name: 'Marathi news', lang: 'mr', type: 'rss', url: gnews('शेतकरी OR शेती OR पीक OR बाजारभाव', 'mr'), max: 20},
  {id: 'gn-hi', name: 'Hindi news', lang: 'hi', type: 'rss', url: gnews('किसान OR खेती OR फसल OR मंडी', 'hi'), max: 15},
  {id: 'gn-en', name: 'India news', lang: 'en', type: 'rss', url: gnews('farmers OR agriculture OR crop India', 'en'), max: 12}
];
let FEEDS = DEFAULT_FEEDS;
if(process.env.NEWS_FEEDS){ try{ const f = JSON.parse(process.env.NEWS_FEEDS); if(Array.isArray(f) && f.length) FEEDS = f; }catch(e){ console.warn('[ankurit] NEWS_FEEDS is not valid JSON — using defaults.'); } }

/* category detection — section names first, then keywords in Marathi, Hindi and English */
const SECTION_CAT = {'market-intelligence': 'market', 'marketintelligence': 'market', 'agriculture-price': 'market', 'bajarbhav': 'market', 'weather-news': 'weather', 'weather': 'weather', 'hawaman': 'weather', 'animal-care': 'livestock', 'pashudhan': 'livestock', 'dairy': 'livestock', 'techno-wan': 'tech', 'technowan': 'tech', 'technology': 'tech', 'yashogatha': 'success', 'success-story': 'success', 'yojana': 'schemes', 'schemes': 'schemes', 'government-schemes': 'schemes'};
const CAT_WORDS = [
  ['weather', /हवामान|पाऊस|पावसा|मान्सून|मॉन्सून|गारपीट|अवकाळी|थंडीची|थंडी |उष्णतेची|चक्रीवादळ|मौसम|बारिश|वर्षा |ओलावृष्टि|आंधी|ठंड |शीतलहर|लू का|\b(weather|rain|rainfall|monsoon|cyclone|heatwave|heat wave|cold wave|imd|hailstorm|drought)\b/i],
  ['market', /बाजारभाव|भावात|भाववाढ|भावाने|बाजार समिती|बाजारात|दरात|दर |आवक|मंडी|हमीभाव|निर्यात|आयात|खरेदी केंद्र|कीमत|दाम|भाव में|\b(msp|mandi|prices?|exports?|imports?|procurement|market)\b/i],
  ['schemes', /योजना|अनुदान|सरकार|शासन|मंत्री|कर्जमाफी|कर्ज|पीकविमा|पीक विमा|भरपाई|पीएम किसान|पीएम-किसान|नमो शेतकरी|सब्सिडी|सरकारी|बीमा|किस्त|मुआवजा|\b(scheme|subsidy|yojana|insurance|pm-kisan|pm kisan|loan|compensation|minister|government|budget|policy)\b/i],
  ['livestock', /पशु|जनावर|दूध|दुग्ध|गाई|गायी|म्हैस|शेळी|कोंबडी|कुक्कुट|पोल्ट्री|मत्स्य|डेअरी|डेयरी|लम्पी|पशुपालन|भैंस|बकरी|मछली|\b(dairy|milk|cattle|goats?|poultry|fisheries|fish farming|livestock|veterinary)\b/i],
  ['tech', /तंत्रज्ञान|ड्रोन|यंत्रसामग्री|कृषी यंत्र|यांत्रिकीकरण|ट्रॅक्टर|ॲप|डिजिटल|सौर पंप|सौरऊर्जा|तकनीक|मशीन|ट्रैक्टर|\b(drones?|technology|tractors?|machinery|digital|app|artificial intelligence|ai|solar|startups?|agritech)\b/i],
  ['success', /यशोगाथा|यशस्वी|प्रयोगशील|लाखांचे उत्पन्न|लाखों की कमाई|सफलता|सफल किसान|\b(success story|inspiring|earns)\b/i],
  ['advisory', /कीड|अळी|नियंत्रण|रोग|की खेती|शेती कशी|फवारणी|खते|खताचे|खत व्यवस्थापन|लागवड|व्यवस्थापन|बियाणे|सिंचन|पेरणी|काढणी|कीट|छिड़काव|खाद|बुवाई|बीज|सिंचाई|किस्म|\b(pests?|diseases?|fertili[sz]ers?|sowing|seeds?|variet(y|ies)|irrigation|harvest|advisory|organic)\b/i]
];
function classify(title, summary, sections){
  for(const s of sections || []){ const k = SECTION_CAT[String(s).toLowerCase()]; if(k) return k; }
  const txt = title + ' ' + summary;
  for(const c of CAT_WORDS) if(c[1].test(title)) return c[0];
  for(const c of CAT_WORDS) if(c[1].test(txt)) return c[0];
  return 'other';
}

/* tiny XML/HTML helpers (no dependencies) */
function decodeEnt(s){
  return String(s || '').replace(/&#x([0-9a-f]+);/gi, function(_, h){ return String.fromCodePoint(parseInt(h, 16)); })
    .replace(/&#(\d+);/g, function(_, d){ return String.fromCodePoint(+d); })
    .replace(/&(amp|lt|gt|quot|apos|nbsp|#39);/g, function(_, e){ return {amp: '&', lt: '<', gt: '>', quot: '"', apos: "'", nbsp: ' ', '#39': "'"}[e]; });
}
function cdata(s){ return String(s || '').replace(/<!\[CDATA\[([\s\S]*?)\]\]>/g, '$1'); }
function tagText(block, name){ const m = block.match(new RegExp('<' + name + '(?:\\s[^>]*)?>([\\s\\S]*?)</' + name + '>', 'i')); return m ? cdata(m[1]).trim() : ''; }
function tagAttr(block, name, attr){ const m = block.match(new RegExp('<' + name + '\\s[^>]*' + attr + '\\s*=\\s*["\']([^"\']+)["\']', 'i')); return m ? decodeEnt(m[1]) : ''; }
function stripHtml(s){ return decodeEnt(decodeEnt(String(s || '')).replace(/<script[\s\S]*?<\/script>|<style[\s\S]*?<\/style>/gi, ' ').replace(/<[^>]+>/g, ' ')).replace(/\s+/g, ' ').trim(); }
function clip(s, n){ s = String(s || '').trim(); if(s.length <= n) return s; const cut = s.slice(0, n); const sp = cut.lastIndexOf(' '); return (sp > n * 0.6 ? cut.slice(0, sp) : cut).replace(/[,;:\s]+$/, '') + '…'; }
function firstImg(html){ const m = decodeEnt(String(html || '')).match(/<img[^>]+src\s*=\s*["']([^"']+)["']/i); return m ? m[1] : ''; }
function absUrl(u, base){ try{ return new URL(u, base).href; }catch(e){ return ''; } }

/* Ask image servers for a large version of a picture (news photos were small thumbnails). */
function hdImg(u){
  if(!u) return u;
  let x = String(u);
  if(/images\.assettype\.com|gumlet|imgix|cloudinary|\?w=\d+/.test(x)) x = x.replace(/([?&])w=\d+/g, '$1w=1200').replace(/([?&])h=\d+&?/g, '$1');
  x = x.replace(/\/(LANDSCAPE|SQUARE|FREE|PORTRAIT|ALTERNATES)_(\d{2,3})\//g, function(m, a){ return '/' + (a === 'ALTERNATES' ? a : 'LANDSCAPE') + '_1200/'; });   /* The Hindu */
  x = x.replace(/(googleusercontent\.com\/[^=\s]+)=[a-z0-9-]+$/i, '$1=w1200');                                        /* Google News */
  x = x.replace(/-\d{2,4}x\d{2,4}(\.(?:jpe?g|png|webp))(\?|$)/i, '$1$2');                                            /* WordPress size suffix */
  x = x.replace(/\/thumb\/(.+?)\/\d+px-([^/?]+)$/, '/thumb/$1/1280px-$2');                                               /* Wikimedia */
  x = x.replace(/([?&])(w|width|imwidth|im_w)=\d{2,3}(?=&|$)/gi, '$1$2=1200').replace(/([?&])(h|height)=\d{2,3}(?=&|$)/gi, '$1$2=675');   /* generic CDN size params (ABP, Loksatta, Sakal …) */
  x = x.replace(/width-\d{2,3},height-\d{2,3}/i, 'width-1200,height-675');                                              /* Maharashtra Times / TOI / NBT */
  x = x.replace(/(width=)\d{2,3}(,height=)\d{2,3}/i, '$11200$2675');                                                  /* NDTV im=FeatureCrop */
  x = x.replace(/\/styles\/[a-z0-9_]+\/public\//i, '/');                                                               /* Zee / Drupal image styles */
  x = x.replace(/\/(\d{2,3})x(\d{2,3})\/((?:[^/]+)\.(?:jpe?g|png|webp))/i, function(m, w, h, f){ return +w < 1000 ? '/1600x900/' + f : m; });   /* Hindustan Times ht-img */
  return x;
}
function smallImg(u){ return !u || /media:thumbnail|=s\d{2,3}|_(1\d\d|2\d\d)\/|w=(1\d\d|2\d\d|3\d\d)\b|thumb/i.test(u); }
function parseFeed(xml, src){
  const blocks = xml.match(/<item[\s>][\s\S]*?<\/item>/gi) || xml.match(/<entry[\s>][\s\S]*?<\/entry>/gi) || [];
  return blocks.map(function(b){
    let title = stripHtml(tagText(b, 'title'));
    const source = stripHtml(tagText(b, 'source'));
    if(source && title.endsWith(' - ' + source)) title = title.slice(0, -(source.length + 3)).trim();
    let link = stripHtml(tagText(b, 'link')) || tagAttr(b, 'link', 'href');
    const rawDesc = tagText(b, 'description') || tagText(b, 'content:encoded') || tagText(b, 'summary') || tagText(b, 'content');
    let summary = stripHtml(rawDesc);
    if(summary && title && summary.replace(/\W/g, '').indexOf(title.replace(/\W/g, '').slice(0, 40)) === 0) summary = '';   /* Google News repeats the headline */
    if(source && summary === source) summary = '';
    let thumb = !tagAttr(b, 'media:content', 'url') && !!tagAttr(b, 'media:thumbnail', 'url');
    let image = tagAttr(b, 'media:content', 'url') || tagAttr(b, 'media:thumbnail', 'url') || (/<enclosure[^>]+type=["']image/i.test(b) ? tagAttr(b, 'enclosure', 'url') : '') || firstImg(tagText(b, 'content:encoded')) || firstImg(rawDesc);
    const d = Date.parse(stripHtml(tagText(b, 'pubDate') || tagText(b, 'dc:date') || tagText(b, 'published') || tagText(b, 'updated')));
    const cats = (b.match(/<category[^>]*>[\s\S]*?<\/category>/gi) || []).map(function(c){ return stripHtml(c).toLowerCase().replace(/\s+/g, '-'); });
    return {title: title, summary: clip(summary, 280), url: link, image: image ? hdImg(absUrl(image, link)) : '', thumb: thumb || (image && smallImg(image)), date: isNaN(d) ? 0 : d, source: String(src.id).indexOf('gn-') === 0 ? (source || src.name) : src.name, lang: src.lang, sections: cats};
  }).filter(function(x){ return x.title && x.url; });
}

async function getText(url, maxBytes){
  const r = await fetch(url, {headers: {'User-Agent': UA, 'Accept': 'application/rss+xml, application/xml, application/json, text/html;q=0.9, */*;q=0.5', 'Accept-Language': 'mr-IN,hi-IN;q=0.9,en-IN;q=0.8'}, redirect: 'follow', signal: AbortSignal.timeout(9000)});
  if(!r.ok) throw new Error('HTTP ' + r.status);
  if(!maxBytes) return r.text();
  const reader = r.body.getReader(), chunks = []; let size = 0;
  while(size < maxBytes){ const x = await reader.read(); if(x.done) break; chunks.push(x.value); size += x.value.length; }
  try{ reader.cancel(); }catch(e){}
  return Buffer.concat(chunks.map(function(c){ return Buffer.from(c); })).toString('utf8');
}

async function fetchQuintype(src){
  const fields = 'id,headline,subheadline,slug,url,hero-image-s3-key,published-at,sections,summary,seo';
  try{
    const txt = await getText(src.base.replace(/\/$/, '') + '/api/v1/stories?limit=' + (src.max || 60) + '&fields=' + fields);
    const j = JSON.parse(txt);
    const list = (j.stories || []).map(function(s){
      const seo = s.seo || {};
      const key = s['hero-image-s3-key'];
      return {
        title: stripHtml(s.headline), summary: clip(stripHtml(s.summary || s.subheadline || seo['meta-description'] || ''), 280),
        url: s.url || (src.base.replace(/\/$/, '') + '/' + String(s.slug || '').replace(/^\//, '')),
        image: key ? 'https://images.assettype.com/' + String(key).split('/').map(encodeURIComponent).join('/') + '?w=1200&auto=format%2Ccompress' : '',
        date: +s['published-at'] || 0, source: src.name, lang: src.lang,
        sections: (s.sections || []).map(function(x){ return String(x.slug || x.name || '').toLowerCase(); })
      };
    }).filter(function(x){ return x.title; });
    if(list.length) return list;
    throw new Error('no stories');
  }catch(e){
    /* Quintype sites also publish an RSS feed */
    const xml = await getText(src.base.replace(/\/$/, '') + '/stories.rss');
    return parseFeed(xml, src);
  }
}
async function fetchSource(src){
  if(src.type === 'quintype') return fetchQuintype(src);
  return parseFeed(await getText(src.url), src);
}

/* Fill in missing photos / summaries from the article page (og:image, og:description). */
const ogCache = new Map();
function ogImage(html){
  const pick = function(p){ const m = html.match(new RegExp('<meta[^>]+(?:property|name)=["\']' + p + '["\'][^>]*content=["\']([^"\']+)["\']', 'i')) || html.match(new RegExp('<meta[^>]+content=["\']([^"\']+)["\'][^>]*(?:property|name)=["\']' + p + '["\']', 'i')); return m ? m[1].replace(/&amp;/g, '&') : ''; };
  return pick('og:image:secure_url') || pick('og:image') || pick('twitter:image') || pick('twitter:image:src');
}
async function enrich(item){
  if(/news\.google\.com/.test(item.url)) return;           /* Google News links are redirects — skip */
  let og = ogCache.get(item.url);
  if(!og){
    try{
      const html = await getText(item.url, 250000);
      const meta = function(p){ const m = html.match(new RegExp('<meta[^>]+(?:property|name)=["\']' + p + '["\'][^>]*content=["\']([^"\']+)["\']', 'i')) || html.match(new RegExp('<meta[^>]+content=["\']([^"\']+)["\'][^>]*(?:property|name)=["\']' + p + '["\']', 'i')); return m ? decodeEnt(m[1]) : ''; };
      og = {image: meta('og:image') || meta('twitter:image'), desc: meta('og:description') || meta('description')};
    }catch(e){ og = {image: '', desc: ''}; }
    ogCache.set(item.url, og);
    if(ogCache.size > 2000) ogCache.delete(ogCache.keys().next().value);
  }
  if((!item.image || item.thumb) && og.image){ item.image = hdImg(absUrl(og.image, item.url)); item.thumb = false; }
  if(!item.summary && og.desc) item.summary = clip(stripHtml(og.desc), 280);
}
async function pool(items, n, fn){ let i = 0; await Promise.all(Array.from({length: n}, async function(){ while(i < items.length){ const it = items[i++]; await fn(it); } })); }

let NEWS = {updated: 0, items: [], sources: []}, newsBusy = null;
function normTitle(s){ return String(s).toLowerCase().replace(/[^\p{L}\p{N}]+/gu, '').slice(0, 70); }
const FARM_RE = /शेत|शेती|शेतकरी|पीक|पिक|कृषि|कृषी|किसान|खेती|फसल|बागायत|फळबाग|फलोत्पादन|भाजीपाला|सब्ज़ी|सब्जी|बियाण|बीज|खत|उर्वरक|खाद|सिंचन|सिंचाई|ठिबक|मंडी|बाजार समिती|हमीभाव|दूध|पशु|गाय|म्हैस|शेळी|कोंबडी|मत्स्य|ऊस|कापूस|सोयाबीन|कांदा|गहू|गेहूं|धान|भात|तूर|हरभरा|डाळिंब|द्राक्ष|केळी|हळद|मका|ज्वारी|बाजरी|पाऊस|हवामान|मौसम|बारिश|\b(farm|farmer|farming|agri|agriculture|crop|crops|harvest|sowing|kharif|rabi|mandi|msp|fertili[sz]er|seed|irrigation|dairy|livestock|horticulture|monsoon|rainfall|pesticide|tractor)\b/i;
async function refreshNews(){
  const status = [], byId = {};
  const main = FEEDS.filter(function(s){ return !s.onlyIfEmpty; });
  const results = await Promise.all(main.map(function(s){ return fetchSource(s).then(function(l){ return {s: s, l: l}; }, function(e){ return {s: s, l: [], e: e}; }); }));
  for(const f of FEEDS.filter(function(s){ return s.onlyIfEmpty; })){
    const dep = results.find(function(r){ return r.s.id === f.onlyIfEmpty; });
    if(dep && dep.l.length) continue;
    try{ results.push({s: f, l: await fetchSource(f)}); }catch(e){ results.push({s: f, l: [], e: e}); }
  }
  const all = [], seen = new Set();
  results.forEach(function(r){
    status.push({id: r.s.id, name: r.s.name, ok: !r.e, count: r.l.length, error: r.e ? String(r.e.message || r.e).slice(0, 120) : undefined});
    if(r.e) console.warn('[ankurit] news source', r.s.id, 'failed:', r.e.message || r.e);
    r.l.slice(0, r.s.max || 20).forEach(function(it){
      const k = normTitle(it.title); if(!k || seen.has(k) || seen.has(it.url)) return; seen.add(k); seen.add(it.url);
      it.id = Buffer.from(it.url).toString('base64').replace(/[^a-z0-9]/gi, '').slice(-16);
      it.priority = r.s.id.indexOf('agrowon') === 0 ? 1 : 0;
      all.push(it); byId[it.id] = it;
    });
  });
  if(!all.length && NEWS.items.length){ NEWS.sources = status; return NEWS; }   /* keep old news if everything failed */
  await pool(all.filter(function(x){ return !x.image || x.thumb || !x.summary; }).slice(0, 50), 6, enrich);
  const now = Date.now();
  all.forEach(function(it){
    if(!it.date || it.date > now + 3600000) it.date = now;
    it.cat = classify(it.title, it.summary, it.sections); delete it.sections;
  });
  /* keep the feed about farming: an uncategorised story stays only if it mentions farming at all (drops lifestyle, film, crime …) */
  const kept = all.filter(function(it){ return it.cat !== 'other' || FARM_RE.test(it.title + ' ' + it.summary); });
  if(kept.length >= 10) { all.length = 0; Array.prototype.push.apply(all, kept); }
  all.sort(function(a, b){ return b.date - a.date; });
  NEWS = {updated: now, items: all.slice(0, 220), sources: status};
  console.log('[ankurit] News refreshed:', NEWS.items.length, 'stories from', status.filter(function(s){ return s.count; }).map(function(s){ return s.id + '(' + s.count + ')'; }).join(', ') || 'no sources');
  return NEWS;
}
function getNews(force){
  const stale = Date.now() - NEWS.updated > NEWS_TTL;
  if((stale || force) && !newsBusy) newsBusy = refreshNews().catch(function(e){ console.warn('[ankurit] news refresh failed', e); return NEWS; }).finally(function(){ newsBusy = null; });
  if(NEWS.items.length && !force && !(ON_VERCEL && stale)) return Promise.resolve(NEWS);   /* serve cached news instantly, refresh in background */
  return newsBusy || Promise.resolve(NEWS);
}
async function handleNews(req, res){
  const force = /[?&]refresh=1/.test(req.url) && rateOk(clientIp(req), 'newsref', 3);
  const n = await getNews(force);
  sendJSON(res, 200, {updated: n.updated, items: n.items, sources: n.sources}, force ? 'no-store' : 'public, max-age=60, s-maxage=600, stale-while-revalidate=1800');
}

/* =====================================================================
   WEATHER — Open-Meteo (free, no key). /api/weather?lat=..&lon=..  or  ?q=District,State
   ===================================================================== */
const WX_BASE = (process.env.WEATHER_BASE_URL || 'https://api.open-meteo.com').replace(/\/$/, '');
const GEO_BASE = (process.env.GEOCODE_BASE_URL || 'https://geocoding-api.open-meteo.com').replace(/\/$/, '');
const wxCache = new Map(), geoCache = new Map();
async function geocode(q){
  const key = q.toLowerCase();
  if(geoCache.has(key)) return geoCache.get(key);
  const parts = q.split(',').map(function(x){ return x.trim(); }).filter(Boolean);
  const name = parts[0], state = (parts[1] || '').toLowerCase();
  const url = GEO_BASE + '/v1/search?count=10&language=en&format=json&countryCode=IN&name=' + encodeURIComponent(name);
  const j = JSON.parse(await getText(url));
  let list = j.results || [];
  if(state){ const m = list.filter(function(r){ return String(r.admin1 || '').toLowerCase() === state; }); if(m.length) list = m; }
  const r = list[0] ? {lat: list[0].latitude, lon: list[0].longitude, name: list[0].name} : null;
  geoCache.set(key, r); if(geoCache.size > 3000) geoCache.delete(geoCache.keys().next().value);
  return r;
}
async function handleWeather(req, res){
  const u = new URL(req.url, 'http://x');
  let lat = parseFloat(u.searchParams.get('lat')), lon = parseFloat(u.searchParams.get('lon')), place = null;
  const q = (u.searchParams.get('q') || '').slice(0, 120);
  if((isNaN(lat) || isNaN(lon)) && q){ place = await geocode(q).catch(function(){ return null; }); if(place){ lat = place.lat; lon = place.lon; } }
  if(isNaN(lat) || isNaN(lon) || Math.abs(lat) > 90 || Math.abs(lon) > 180) return sendJSON(res, 400, {error: 'location_not_found'});
  const key = 'v2|' + lat.toFixed(2) + ',' + lon.toFixed(2), hit = wxCache.get(key);
  if(hit && Date.now() - hit.at < 20 * 60000) return sendJSON(res, 200, Object.assign({place: place && place.name}, hit.data), 'public, max-age=300, s-maxage=900');
  const url = WX_BASE + '/v1/forecast?latitude=' + lat + '&longitude=' + lon + '&timezone=Asia%2FKolkata&forecast_days=7' +
    '&current=temperature_2m,relative_humidity_2m,apparent_temperature,precipitation,weather_code,wind_speed_10m,wind_direction_10m,is_day' +
    '&hourly=temperature_2m,precipitation_probability,precipitation,weather_code,wind_speed_10m,relative_humidity_2m,dew_point_2m,wind_gusts_10m,et0_fao_evapotranspiration' +
    '&daily=weather_code,temperature_2m_max,temperature_2m_min,precipitation_sum,precipitation_probability_max,wind_speed_10m_max,uv_index_max,sunrise,sunset,et0_fao_evapotranspiration';
  try{
    const j = JSON.parse(await getText(url));
    if(!j.current || !j.daily) throw new Error('bad weather data');
    const data = {lat: lat, lon: lon, at: Date.now(), current: j.current, hourly: j.hourly, daily: j.daily};
    wxCache.set(key, {at: Date.now(), data: data});
    if(wxCache.size > 500) wxCache.delete(wxCache.keys().next().value);
    sendJSON(res, 200, Object.assign({place: place && place.name}, data), 'public, max-age=300, s-maxage=900');
  }catch(e){
    console.warn('[ankurit] weather failed:', e.message);
    if(hit) return sendJSON(res, 200, Object.assign({place: place && place.name, stale: true}, hit.data));
    sendJSON(res, 502, {error: 'weather_unavailable'});
  }
}

/* =====================================================================
   CROP PHOTOS — lead photo of each crop's Wikipedia article (cached for 7 days).
   ===================================================================== */
const WIKI_BASE = (process.env.WIKI_BASE_URL || 'https://en.wikipedia.org').replace(/\/$/, '');
const CROP_WIKI = {
  rice:'Rice', wheat:'Wheat', jowar:'Sorghum bicolor', bajra:'Pearl millet', maize:'Maize', ragi:'Eleusine coracana', vari:'Panicum sumatrense',
  tur:'Pigeon pea', chana:'Chickpea', moong:'Mung bean', urad:'Vigna mungo', matki:'Vigna aconitifolia', chavali:'Cowpea', kulith:'Macrotyloma uniflorum', masoor:'Lentil', pavta:'Lablab', rajma:'Kidney bean',
  soybean:'Soybean', groundnut:'Peanut', mustard:'Brassica juncea', sunflower:'Common sunflower', safflower:'Safflower', sesame:'Sesame', niger:'Guizotia abyssinica', linseed:'Flax', castor:'Ricinus',
  cotton:'Cotton', sugarcane:'Sugarcane', mulberry:'Morus alba', betel:'Betel', arecanut:'Areca nut',
  turmeric:'Turmeric', chilli:'Chili pepper', garlic:'Garlic', ginger:'Ginger', blackpepper:'Black pepper',
  onion:'Onion', tomato:'Tomato', potato:'Potato', brinjal:'Eggplant', okra:'Okra', cabbage:'Cabbage', cauliflower:'Cauliflower', cucumber:'Cucumber', bottlegourd:'Calabash', bittergourd:'Momordica charantia', ridgegourd:'Luffa acutangula', spongegourd:'Luffa aegyptiaca', snakegourd:'Trichosanthes cucumerina', pumpkin:'Pumpkin', ivygourd:'Coccinia grandis', drumstick:'Moringa oleifera', clusterbean:'Guar', frenchbean:'Green bean', ghevada:'Hyacinth bean', carrot:'Carrot', radish:'Radish', beetroot:'Beetroot', sweetpotato:'Sweet potato', peas:'Pea', capsicum:'Bell pepper', colocasia:'Taro', suran:'Amorphophallus paeoniifolius',
  methi:'Fenugreek', palak:'Spinach', kothimbir:'Coriander', shepu:'Dill', lalmath:'Amaranthus tricolor', ambadi:'Roselle (plant)', mint:'Mentha', curryleaf:'Curry tree',
  banana:'Banana', pomegranate:'Pomegranate', mango:'Mango', lime:'Key lime', chiku:'Sapodilla', guava:'Common guava', custardapple:'Annona squamosa', grapes:'Grape', orange:'Mandarin orange', mosambi:'Citrus limetta', fig:'Common fig', cashew:'Cashew', coconut:'Coconut', jackfruit:'Jackfruit', kokum:'Garcinia indica', jamun:'Syzygium cumini', ber:'Ziziphus mauritiana', amla:'Phyllanthus emblica', tamarind:'Tamarind', watermelon:'Watermelon', muskmelon:'Muskmelon',
  marigold:'Tagetes erecta', rose:'Rose', shevanti:'Chrysanthemum', tuberose:'Polianthes tuberosa', mogra:'Jasminum sambac', aster:'Callistephus',
  lucerne:'Alfalfa', napier:'Cenchrus purpureus',
  dragonfruit:'Pitaya', avocado:'Avocado', strawberry:'Strawberry', broccoli:'Broccoli', ccapsicum:'Capsicum', cherrytomato:'Cherry tomato', zucchini:'Zucchini', lettuce:'Iceberg lettuce', quinoa:'Quinoa', chia:'Salvia hispanica', kiwi:'Kiwifruit', blueberry:'Blueberry', passionfruit:'Passiflora edulis', saffron:'Saffron', mushroom:'Pleurotus ostreatus', papaya:'Papaya', datepalm:'Phoenix dactylifera', sweetcorn:'Sweet corn'
};
const IMG_CACHE_FILE = ON_VERCEL ? '/tmp/ankurit-crop-photos.json' : path.join(__dirname, '.crop-photos.json');
let cropImgs = {at: 0, map: {}}, cropImgBusy = null;
try{ cropImgs = JSON.parse(fs.readFileSync(IMG_CACHE_FILE, 'utf8')); if(cropImgs.v !== 5) cropImgs.at = 0; }catch(e){}
/* second-choice article titles, tried when the first one has no photo */
const CROP_WIKI_ALT = {vari:'Little millet', jowar:'Sorghum', ragi:'Finger millet', matki:'Moth bean', kulith:'Horse gram', pavta:'Lablab purpureus', ghevada:'Lablab', rajma:'Common bean', niger:'Niger seed', castor:'Castor oil plant', mulberry:'Mulberry', betel:'Piper betle', arecanut:'Areca catechu', bottlegourd:'Lagenaria siceraria', bittergourd:'Bitter melon', ridgegourd:'Luffa', spongegourd:'Luffa cylindrica', snakegourd:'Snake gourd', ivygourd:'Ivy gourd', drumstick:'Moringa', clusterbean:'Cyamopsis tetragonoloba', suran:'Elephant foot yam', lalmath:'Amaranth', ambadi:'Hibiscus sabdariffa', mint:'Mentha spicata', curryleaf:'Murraya koenigii', lime:'Lime (fruit)', chiku:'Manilkara zapota', custardapple:'Sugar-apple', orange:'Orange (fruit)', mosambi:'Sweet lemon', kokum:'Kokum', jamun:'Jambul', ber:'Indian jujube', amla:'Indian gooseberry', tuberose:'Tuberose', mogra:'Arabian jasmine', aster:'Callistephus chinensis', napier:'Napier grass', lucerne:'Medicago sativa', lettuce:'Lettuce', passionfruit:'Passion fruit', mushroom:'Oyster mushroom', chia:'Chia seed', ccapsicum:'Bell pepper', marigold:'Tagetes', shevanti:'Chrysanthemum indicum', dragonfruit:'Selenicereus undatus', vigna:'', colocasia:'Colocasia esculenta'};
async function wikiThumbs(titleOf){
  const ids = Object.keys(titleOf), map = {};
  for(let i = 0; i < ids.length; i += 40){
    const chunk = ids.slice(i, i + 40);
    const url = WIKI_BASE + '/w/api.php?action=query&format=json&formatversion=2&redirects=1&prop=pageimages&piprop=thumbnail&pithumbsize=1280&titles=' + encodeURIComponent(chunk.map(function(id){ return titleOf[id]; }).join('|'));
    const j = JSON.parse(await getText(url));
    const q = j.query || {}, back = {};
    chunk.forEach(function(id){ back[titleOf[id]] = (back[titleOf[id]] || []).concat(id); });
    (q.normalized || []).concat(q.redirects || []).forEach(function(n){ if(back[n.from]) back[n.to] = (back[n.to] || []).concat(back[n.from]); });
    (q.pages || []).forEach(function(pg){ if(pg.thumbnail && pg.thumbnail.source) (back[pg.title] || []).forEach(function(id){ map[id] = pg.thumbnail.source; }); });
  }
  return map;
}
/* Real photos: search Wikimedia Commons for a JPEG photo of the crop in the field.
   Your own photos in public/img/crops/<id>.jpg (or .png/.webp) always win. */
const COMMONS_BASE = (process.env.COMMONS_BASE_URL || 'https://commons.wikimedia.org').replace(/\/$/, '');
const FRUIT_IDS = 'banana pomegranate mango lime chiku guava custardapple grapes orange mosambi fig cashew coconut jackfruit kokum jamun ber amla tamarind watermelon muskmelon dragonfruit avocado strawberry kiwi blueberry passionfruit papaya datepalm cherrytomato'.split(' ');
const FLOWER_IDS = 'marigold rose shevanti tuberose mogra aster saffron'.split(' ');
const PHOTO_Q = {rice:'paddy field rice India', wheat:'wheat field', jowar:'sorghum field', bajra:'pearl millet field', maize:'maize field', ragi:'finger millet field', vari:'little millet', tur:'pigeon pea pods plant', chana:'chickpea plant pods', moong:'mung bean plant', urad:'black gram plant', matki:'moth bean plant', chavali:'cowpea pods', kulith:'horse gram plant', masoor:'lentil plant', pavta:'lablab beans pods', rajma:'kidney bean plant', soybean:'soybean field', groundnut:'peanut plant field', mustard:'mustard field flowers', sunflower:'sunflower field', safflower:'safflower field', sesame:'sesame plant flowers', niger:'Guizotia abyssinica field', linseed:'flax field', castor:'castor plant', cotton:'cotton field bolls', sugarcane:'sugarcane field', mulberry:'mulberry plantation sericulture', betel:'betel leaf vine', arecanut:'areca nut palm', turmeric:'turmeric plant field', chilli:'chilli plant green chillies', garlic:'garlic bulbs field', ginger:'ginger plant', blackpepper:'black pepper vine berries', onion:'onion field', tomato:'tomato plant fruits', potato:'potato field', brinjal:'brinjal plant', okra:'okra plant', cabbage:'cabbage field', cauliflower:'cauliflower field', capsicum:'capsicum plant', cucumber:'cucumber plant', bottlegourd:'bottle gourd vine', bittergourd:'bitter gourd vine', ridgegourd:'ridge gourd vine', spongegourd:'sponge gourd vine', snakegourd:'snake gourd', pumpkin:'pumpkin field', ivygourd:'ivy gourd tindora', drumstick:'moringa pods tree', clusterbean:'cluster bean guar plant', frenchbean:'green beans plant', ghevada:'hyacinth bean pods', peas:'green peas pods plant', carrot:'carrot harvest', radish:'radish harvest', beetroot:'beetroot harvest', sweetpotato:'sweet potato tubers', colocasia:'taro colocasia leaves', suran:'elephant foot yam', methi:'fenugreek leaves', palak:'spinach plants', kothimbir:'coriander leaves plant', shepu:'dill plant', lalmath:'red amaranth leaves', ambadi:'roselle plant leaves', mint:'mint plant', curryleaf:'curry leaves plant', lucerne:'alfalfa field', napier:'napier grass', broccoli:'broccoli plant', zucchini:'zucchini plant', lettuce:'iceberg lettuce field', quinoa:'quinoa field', chia:'chia plant', mushroom:'oyster mushroom', sweetcorn:'sweet corn cob', ccapsicum:'red yellow bell peppers'};
const BAD_PHOTO = /(\bdish\b|curry|recipe|cooked|\bsoup\b|thali|\bsweets?\b|\bcake\b|\bjuice\b|\bpowder\b|\bflour\b|\bpickle|\bmenu\b|\bshop\b|packet|\bbottle|\bmaps?\b|diagram|illustration|drawing|\bplate\b|herbarium|köhler|kohler|\blogo|\bstamp|\bicon|\bchart|botanical|engraving|painting|sketch|\bseal\b|\bflag\b|coat of arms|\.svg|\.gif|\.tiff?$)/i;
function photoQuery(id){ if(PHOTO_Q[id]) return PHOTO_Q[id]; const t = CROP_WIKI[id] || id; return FLOWER_IDS.indexOf(id) > -1 ? t + ' flower' : (FRUIT_IDS.indexOf(id) > -1 ? t + ' fruit' : t + ' plant'); }
/* Score a Commons photo for use as a crop card: a sharp, wide, real photo of the plant growing in the field.
   Food, seeds in a heap, market stalls, diseases, insects, drawings and tiny files score low or are dropped. */
const GOOD_WORDS = /\b(field|fields|farm|farming|plantation|crop|crops|cultivation|cultivated|growing|grown|plant|plants|tree|trees|orchard|garden|flowering|blossom|in bloom|bush|shrub|vine|vineyard|paddy|terrace|agricultur)/i;
const PLACE_WORDS = /\b(india|indian|maharashtra|karnataka|gujarat|punjab|kerala|tamil|andhra|telangana|madhya|rajasthan|pune|nashik|satara|kolhapur|vidarbha|marathwada)\b/i;
const WEAK_WORDS = /\b(seeds?|grains?|kernels?|market|vendor|stall|sale|selling|harvested|pile|heap|sack|bag|basket|close-?up|macro|cross[ -]?section|sliced|peeled|cut|halved|isolated|white background|studio|leaf spot|disease|blight|rust|pest|insect|larva|caterpillar|damage|infected|microscop|dried|roasted|raw|split|dal)\b/i;
function photoScore(pg, ii, id, rank, qi){
  const w = ii.width || 0, h = ii.height || 0, t = String(pg.title || '').replace(/^File:/, '').replace(/[_-]+/g, ' ');
  if(!/jpeg/.test(ii.mime || '') || BAD_PHOTO.test(t) || w < 800 || h < 500) return -99;
  const ar = w / h; let sc = 0;
  sc += ar >= 1.25 && ar <= 1.9 ? 3 : (ar >= 1.0 && ar <= 2.2 ? 1 : -3);       /* cards and banners are wide */
  sc += w >= 2400 ? 2 : (w >= 1400 ? 1 : 0);                                    /* big originals give sharp 1280 px copies */
  if(GOOD_WORDS.test(t)) sc += 2;
  if(PLACE_WORDS.test(t)) sc += 1;
  if(WEAK_WORDS.test(t) && !(FRUIT_IDS.indexOf(id) > -1 && /\bfruits?\b/i.test(t))) sc -= 3;
  if(FRUIT_IDS.indexOf(id) > -1 && /\b(tree|orchard|on the|hanging|bunch)\b/i.test(t)) sc += 1;
  if(FLOWER_IDS.indexOf(id) > -1 && /\b(flower|bloom|blossom|field|farm)\b/i.test(t)) sc += 1;
  if(qi) sc += 3;                                                               /* Commons "Quality images" are sharp and well exposed */
  return sc - rank * 0.15;
}
async function commonsSearch(q, limit, meta){
  const url = COMMONS_BASE + '/w/api.php?action=query&format=json&formatversion=2&generator=search&gsrnamespace=6&gsrlimit=' + limit + '&prop=imageinfo&iiprop=url|mime|size' + (meta ? '|extmetadata&iiextmetadatafilter=LicenseShortName|Artist' : '') + '&iiurlwidth=1280&gsrsearch=' + encodeURIComponent(q + ' filetype:bitmap');
  const j = JSON.parse(await getText(url));
  return ((j.query || {}).pages || []).sort(function(a, b){ return (a.index || 0) - (b.index || 0); });
}
async function rankedPhotos(id, qs, meta){
  const out = [], seen = new Set();
  for(const q of qs){
    let pages = []; try{ pages = await commonsSearch(q.q, q.n, meta); }catch(e){ continue; }
    pages.forEach(function(pg, i){
      const ii = (pg.imageinfo || [])[0]; if(!ii) return;
      const u = ii.thumburl || ii.url; if(!u || seen.has(u)) return;
      const sc = photoScore(pg, ii, id, i, q.qi); if(sc <= -50) return;
      const em = ii.extmetadata || {}, txt = function(k){ return em[k] ? String(em[k].value || '').replace(/<[^>]+>/g, '').trim() : ''; };
      seen.add(u); out.push({url: u, title: String(pg.title || '').replace(/^File:/, '').replace(/\.[a-z]+$/i, ''), file: String(pg.title || ''), score: Math.round(sc * 100) / 100, w: ii.width, h: ii.height, license: txt('LicenseShortName'), artist: txt('Artist')});
    });
  }
  return out.sort(function(a, b){ return b.score - a.score; });
}
/* Automatic crop photo: the first good result of a plain Commons search for the crop plant (same picker as v8.0,
   which gave the best-looking photos). Food, drawings, maps and small files are skipped. */
async function firstPhoto(id, meta){
  const url = COMMONS_BASE + '/w/api.php?action=query&format=json&formatversion=2&generator=search&gsrnamespace=6&gsrlimit=8&prop=imageinfo&iiprop=url|mime|size' + (meta ? '|extmetadata&iiextmetadatafilter=LicenseShortName|Artist' : '') + '&iiurlwidth=1280&gsrsearch=' + encodeURIComponent(photoQuery(id) + ' filetype:bitmap');
  const j = JSON.parse(await getText(url));
  const pages = ((j.query || {}).pages || []).sort(function(a, b){ return (a.index || 0) - (b.index || 0); });
  for(const pg of pages){
    const ii = (pg.imageinfo || [])[0]; if(!ii) continue;
    if(!/jpeg/.test(ii.mime || '') || BAD_PHOTO.test(pg.title || '') || (ii.width || 0) < 500 || (ii.height || 0) < 300) continue;
    const em = ii.extmetadata || {}, txt = function(k){ return em[k] ? String(em[k].value || '').replace(/<[^>]+>/g, '').trim() : ''; };
    return {url: ii.thumburl || ii.url, file: String(pg.title || ''), title: String(pg.title || '').replace(/^File:/, '').replace(/\.[a-z]+$/i, ''), w: ii.width, h: ii.height, license: txt('LicenseShortName'), artist: txt('Artist')};
  }
  return null;
}
async function commonsPhoto(id){ const p = await firstPhoto(id); return p ? p.url : ''; }
/* Photos picked by you on the in-app photo review page (#photos) and saved in public/img/crop-photos.json */
let chosenCache = null;
function chosenPhotos(){
  if(chosenCache && Date.now() - chosenCache.at < 60000) return chosenCache.map;
  let map = {}; try{ const j = JSON.parse(fs.readFileSync(path.join(PUBLIC_DIR, 'img', 'crop-photos.json'), 'utf8')); Object.keys(j).forEach(function(k){ if(/^[a-z]+$/.test(k) && /^https:\/\/upload\.wikimedia\.org\//.test(String(j[k]))) map[k] = j[k]; }); }catch(e){}
  chosenCache = {at: Date.now(), map: map}; return map;
}
async function photoCandidates(id){
  const base = CROP_WIKI[id] || id, q = photoQuery(id);
  const list = await rankedPhotos(id, [{q: q, n: 15}, {q: base + ' field', n: 15}, {q: base + ' crop farm', n: 10}]);
  return list.slice(0, 12).map(function(p){ return {url: p.url, title: p.title}; });
}
/* Photo library from your own folders (no code changes needed — just add files and push):
     public/img/crops/<cropId>.jpg                 crop photo
     public/img/pests/<pestId>.jpg                 insect / pest (किडी) photo, used for every crop with that pest
     public/img/diseases/<diseaseId>.jpg           disease (रोग) photo
     public/img/pests/<cropId>-<pestId>.jpg        crop-specific photo (wins over the general one)
     public/img/diseases/<cropId>-<diseaseId>.jpg
   Extra photos: add -2, -3 … before the extension (thrips-2.jpg). Allowed: .jpg .jpeg .png .webp */
let libCache = {at: 0, data: null};
function photoLibrary(){
  if(libCache.data && Date.now() - libCache.at < (ON_VERCEL ? 3600000 : 5000)) return libCache.data;
  const scan = function(sub){
    const out = {}, dir = path.join(PUBLIC_DIR, 'img', sub);
    try{ fs.readdirSync(dir).sort().forEach(function(f0){ const f = f0.toLowerCase().replace(/[\s_]+/g, ''); const m = f.match(/^([a-z][a-z0-9]*(?:-[a-z][a-z0-9]*)?)(?:-(\d+))?\.(jpe?g|png|webp)$/i); if(!m) return; const k = m[1].toLowerCase(); (out[k] = out[k] || []).push('/img/' + sub + '/' + encodeURIComponent(f0)); }); }catch(e){}
    return out;
  };
  const crops = {}; Object.entries(scan('crops')).forEach(function(e){ crops[e[0]] = e[1][0]; });
  libCache = {at: Date.now(), data: {crops: crops, pests: scan('pests'), diseases: scan('diseases')}};
  return libCache.data;
}

function ownPhotos(){
  const dir = path.join(PUBLIC_DIR, 'img', 'crops'), map = {};
  /* forgiving names: "Date Palm.webp", "date_palm.JPG", "date-palm.png" all mean datepalm */
  try{ fs.readdirSync(dir).forEach(function(f){ const m = f.match(/^(.+)\.(jpe?g|png|webp)$/i); if(!m) return; const id = m[1].toLowerCase().replace(/[\s_\-]+/g, ''); if(/^[a-z]+$/.test(id)){ let v = ''; try{ v = '?v=' + fs.statSync(path.join(dir, f)).size.toString(36); }catch(e){} map[id] = '/img/crops/' + encodeURIComponent(f) + v; } }); }catch(e){}
  return map;
}
async function loadCropImgs(){
  const ids = Object.keys(CROP_WIKI), map = {};
  await pool(ids.slice(), ON_VERCEL ? 10 : 4, async function(id){ try{ const u = await commonsPhoto(id); if(u) map[id] = u; }catch(e){} });
  const missing = {};
  ids.forEach(function(id){ if(!map[id]) missing[id] = CROP_WIKI[id]; });
  if(Object.keys(missing).length){
    const w = await wikiThumbs(missing).catch(function(){ return {}; });
    Object.assign(map, w);
    const alt = {}; Object.keys(missing).forEach(function(id){ if(!map[id] && CROP_WIKI_ALT[id]) alt[id] = CROP_WIKI_ALT[id]; });
    if(Object.keys(alt).length) Object.assign(map, await wikiThumbs(alt).catch(function(){ return {}; }));
  }
  const n = Object.keys(map).length, total = ids.length;
  if(n){
    cropImgs = {at: Date.now() - (n < total ? 6 * 86400000 : 0), map: map, v: 5};
    fs.writeFile(IMG_CACHE_FILE, JSON.stringify(cropImgs), function(){});
    console.log('[ankurit] Crop photos ready:', n + '/' + total + (n < total ? ' (no photo: ' + ids.filter(function(id){ return !map[id]; }).join(', ') + ')' : ''));
  }
  return cropImgs;
}
function getCropImgs(){
  if(Date.now() - cropImgs.at > 7 * 86400000 && !cropImgBusy) cropImgBusy = loadCropImgs().catch(function(e){ console.warn('[ankurit] crop photos failed:', e.message); return cropImgs; }).finally(function(){ cropImgBusy = null; });
  if(Object.keys(cropImgs.map).length) return Promise.resolve(cropImgs);
  return cropImgBusy || Promise.resolve(cropImgs);
}

/* quick AI self-test: open http://localhost:3000/api/ai-check */
async function handleAICheck(req, res){
  /* owner-only: it makes real AI calls and names your keys. Locally it is open; online it needs ?token=<ADMIN_TOKEN>. */
  const tok = new URL(req.url, 'http://x').searchParams.get('token') || '';
  const local = !ON_VERCEL && /^(::1|127\.0\.0\.1|::ffff:127\.0\.0\.1)$/.test(String(req.socket && req.socket.remoteAddress));
  if(!local && !(process.env.ADMIN_TOKEN && tok === process.env.ADMIN_TOKEN)) return sendJSON(res, 404, {error: 'not_found'});
  if(!rateOk(clientIp(req), 'aicheck', 3)) return sendJSON(res, 429, {error: 'rate_limited'});
  if(!ANY_AI) return sendJSON(res, 200, {ok: false, problem: 'No AI key in .env — add GEMINI_API_KEY (and optionally GROQ_API_KEY / MISTRAL_API_KEY).'});
  const ping = {messages: [{role: 'user', content: 'Reply with the single word OK.'}], task: 'short'};
  const results = [];
  /* every Gemini key on its own */
  for(const key of GEMINI_KEYS){
    const t0 = Date.now(); let text = '', model = '', problem = '';
    const models = (await listGeminiModels()).filter(function(m){ return !badModels.has(m); });
    for(const m of models){
      try{ text = ''; await streamGemini(m, ping, function(t){ text += t; }, false, false, key); model = m; problem = ''; break; }
      catch(e){ problem = e.message; if(e.code === 'not_granted') break; if(e.badModel) badModels.add(m); if(e.code === 'busy') resting.set(m, Date.now() + 120000); }
    }
    results.push({service: 'Gemini ' + keyTag(key) + ' (…' + key.slice(-4) + ')', ok: !!model, model: model || undefined, seconds: Math.round((Date.now() - t0) / 100) / 10, problem: model ? undefined : problem});
  }
  for(const bk of BACKUPS){
    const t0 = Date.now(); let text = '';
    try{ await openaiProvider(ping, function(t){ text += t; }, null, bk); results.push({service: bk.name, ok: true, model: bk.model, photo_model: bk.vision || 'none (text only)', seconds: Math.round((Date.now() - t0) / 100) / 10}); }
    catch(e){ results.push({service: bk.name, ok: false, model: bk.model, problem: e.message}); }
  }
  const okCount = results.filter(function(r){ return r.ok; }).length;
  sendJSON(res, 200, {ok: okCount > 0, working: okCount + ' of ' + results.length, services: results,
    tip: okCount === 0 ? 'No AI service is working right now. If Gemini says "busy", wait 1–2 minutes. Add free backup keys (GROQ_API_KEY, MISTRAL_API_KEY) in .env so the app keeps working.' : (BACKUPS.length === 0 ? 'Tip: add a free GROQ_API_KEY or MISTRAL_API_KEY in .env as a backup for busy times.' : undefined)});
}

/* =====================================================================
   LOCATION NAMES — GPS → village / town, taluka, district, state.
   OpenStreetMap Nominatim (free, no key; max 1 request per second), with
   BigDataCloud as a backup. Results are cached.
   ===================================================================== */
const NOMINATIM = (process.env.NOMINATIM_BASE_URL || 'https://nominatim.openstreetmap.org').replace(/\/$/, '');
const BDC = (process.env.BDC_BASE_URL || 'https://api.bigdatacloud.net').replace(/\/$/, '');
const GEO_UA = 'Ankurit-farm-app/4.1 (self-hosted farmer advisory app)';
const geoCache2 = new Map(); let lastNomi = 0;
/* OpenStreetMap allows max 1 request per second: requests go through a one-at-a-time queue,
   identical requests share one answer, and when the queue is long we fail fast so the backup service answers instead. */
let nomiChain = Promise.resolve(), nomiDepth = 0; const nomiInflight = new Map();
function nomi(pathq){
  if(nomiInflight.has(pathq)) return nomiInflight.get(pathq);
  if(nomiDepth >= 4) return Promise.reject(Object.assign(new Error('geo queue full'), {busy: true}));
  nomiDepth++;
  const p = nomiChain.then(async function(){
    const wait = 1100 - (Date.now() - lastNomi); if(wait > 0) await sleep(wait);
    lastNomi = Date.now();
    const r = await fetch(NOMINATIM + pathq, {headers: {'User-Agent': GEO_UA, 'Accept': 'application/json'}, signal: AbortSignal.timeout(9000)});
    if(!r.ok) throw new Error('HTTP ' + r.status);
    return r.json();
  });
  nomiChain = p.catch(function(){}); nomiInflight.set(pathq, p);
  p.then(function(){}, function(){}).then(function(){ nomiDepth--; nomiInflight.delete(pathq); });
  return p;
}
function pickPlace(a){
  a = a || {};
  return {
    place: a.village || a.hamlet || a.town || a.city || a.suburb || a.neighbourhood || a.municipality || a.locality || a.county || '',
    taluka: a.subdistrict || a.county || a.municipality || '',
    district: (a.state_district || a.district || a.county || '').replace(/\s+(District|district|जिल्हा|ज़िला|जिला)$/, '').trim(),
    state: a.state || a.region || '',
    pin: a.postcode || ''
  };
}
async function reverseGeo(lat, lon, lang){
  const key = lat.toFixed(4) + ',' + lon.toFixed(4) + ',' + lang;
  if(geoCache2.has(key)) return geoCache2.get(key);
  let out = null;
  try{
    const en = await nomi('/reverse?format=jsonv2&addressdetails=1&zoom=16&accept-language=en&lat=' + lat + '&lon=' + lon);
    const e = pickPlace(en.address);
    let local = e;
    if(lang !== 'en'){ try{ const lo = await nomi('/reverse?format=jsonv2&addressdetails=1&zoom=16&accept-language=' + lang + ',en&lat=' + lat + '&lon=' + lon); local = pickPlace(lo.address); }catch(_){} }
    out = {en: e, local: local, source: 'OpenStreetMap'};
  }catch(err){
    const j = JSON.parse(await getText(BDC + '/data/reverse-geocode-client?latitude=' + lat + '&longitude=' + lon + '&localityLanguage=en'));
    const adm = ((j.localityInfo || {}).administrative || []);
    const dist = (adm.find(function(x){ return x.adminLevel === 5; }) || {}).name || '';
    const e = {place: j.locality || j.city || '', taluka: (adm.find(function(x){ return x.adminLevel === 6; }) || {}).name || '', district: dist.replace(/\s+district$/i, ''), state: j.principalSubdivision || '', pin: j.postcode || ''};
    out = {en: e, local: e, source: 'BigDataCloud'};
  }
  geoCache2.set(key, out); if(geoCache2.size > 3000) geoCache2.delete(geoCache2.keys().next().value);
  return out;
}
async function handleRevGeo(req, res){
  const u = new URL(req.url, 'http://x'), lat = parseFloat(u.searchParams.get('lat')), lon = parseFloat(u.searchParams.get('lon')), lang = (u.searchParams.get('lang') || 'en').replace(/[^a-z]/g, '').slice(0, 2) || 'en';
  if(isNaN(lat) || isNaN(lon) || Math.abs(lat) > 90 || Math.abs(lon) > 180) return sendJSON(res, 400, {error: 'bad_location'});
  try{ sendJSON(res, 200, await reverseGeo(lat, lon, lang), 'public, max-age=86400'); }
  catch(e){ console.warn('[ankurit] reverse geocode failed:', e.message); sendJSON(res, 502, {error: 'not_found'}); }
}
async function handleGeoSearch(req, res){
  const u = new URL(req.url, 'http://x'), q = (u.searchParams.get('q') || '').trim().slice(0, 80), lang = (u.searchParams.get('lang') || 'en').replace(/[^a-z]/g, '').slice(0, 2) || 'en';
  if(q.length < 2) return sendJSON(res, 200, {results: []});
  const key = 's|' + q.toLowerCase() + '|' + lang;
  try{
    let out = geoCache2.get(key);
    if(!out){
      const j = await nomi('/search?format=jsonv2&addressdetails=1&limit=8&countrycodes=in&accept-language=' + lang + ',en&q=' + encodeURIComponent(q));
      out = {results: (j || []).map(function(r){ const p = pickPlace(r.address); return {lat: +r.lat, lon: +r.lon, name: p.place || String(r.display_name || '').split(',')[0], taluka: p.taluka, district: p.district, state: p.state, label: String(r.display_name || '').split(',').slice(0, 4).join(',')}; })};
      geoCache2.set(key, out); if(geoCache2.size > 3000) geoCache2.delete(geoCache2.keys().next().value);
    }
    sendJSON(res, 200, out, 'public, max-age=86400');
  }catch(e){
    /* backup: Open-Meteo place search (also free, no key) */
    try{
      const j = JSON.parse(await getText(GEO_BASE + '/v1/search?count=8&language=' + (lang === 'en' ? 'en' : lang) + '&format=json&countryCode=IN&name=' + encodeURIComponent(q)));
      const out = {results: (j.results || []).map(function(r){ return {lat: r.latitude, lon: r.longitude, name: r.name, taluka: r.admin3 || '', district: String(r.admin2 || '').replace(/\s+district$/i, ''), state: r.admin1 || '', label: [r.name, r.admin3, r.admin2, r.admin1].filter(Boolean).join(', ')}; }), source: 'open-meteo'};
      if(out.results.length){ geoCache2.set(key, out); if(geoCache2.size > 3000) geoCache2.delete(geoCache2.keys().next().value); }
      return sendJSON(res, 200, out, out.results.length ? 'public, max-age=86400' : 'no-store');
    }catch(e2){ console.warn('[ankurit] place search failed:', e.message, '/', e2.message); sendJSON(res, 502, {results: [], error: 'search_failed'}); }
  }
}

/* =====================================================================
   FULL ARTICLE TEXT — so "Simple words" explains the whole news, not only the headline.
   Only for links that are in our own news list (safe).
   ===================================================================== */
const articleCache = new Map();
function extractArticle(html){
  let body = '';
  const ld = html.match(/<script[^>]+application\/ld\+json[^>]*>([\s\S]*?)<\/script>/gi) || [];
  for(const blk of ld){
    try{
      const raw = blk.replace(/^<script[^>]*>|<\/script>$/gi, '');
      const j = JSON.parse(raw), list = Array.isArray(j) ? j : (j['@graph'] || [j]);
      for(const it of list){ if(it && it.articleBody && String(it.articleBody).length > body.length) body = String(it.articleBody); }
    }catch(e){}
  }
  if(body.length < 300){
    const area = (html.match(/<article[\s\S]*?<\/article>/i) || [html])[0];
    const paras = (area.match(/<p[\s>][\s\S]*?<\/p>/gi) || []).map(stripHtml).filter(function(p){ return p.length > 50 && !/(cookie|subscribe|copyright|all rights reserved|download app|follow us|whatsapp channel)/i.test(p); });
    const joined = paras.join('\n');
    if(joined.length > body.length) body = joined;
  }
  return stripHtml(body).replace(/\s{2,}/g, ' ').slice(0, 6000);
}
async function handleArticle(req, res){
  const u = new URL(req.url, 'http://x'), url = u.searchParams.get('url') || '';
  let item = (NEWS.items || []).find(function(n){ return n.url === url; });
  /* on Vercel each function starts with empty memory: load the feed list once so known articles can be read */
  if(!item && url && !NEWS.items.length){ try{ await getNews(false); }catch(e){} item = (NEWS.items || []).find(function(n){ return n.url === url; }); }
  if(!item) return sendJSON(res, 404, {text: ''});
  if(/news\.google\.com/.test(url)) return sendJSON(res, 200, {text: '', note: 'redirect_link'});
  if(articleCache.has(url)){ const c = articleCache.get(url); return sendJSON(res, 200, {text: c.text, image: c.image}, 'public, max-age=3600'); }
  try{
    const html = await getText(url, 900000);
    /* the article's own large share photo (og:image, usually 1200 px) — the app uses it when the feed photo is small */
    const og = ogImage(html);
    const c = {text: extractArticle(html), image: og ? hdImg(absUrl(og, url)) : ''};
    if(!/^https?:\/\//i.test(c.image)) c.image = '';
    articleCache.set(url, c); if(articleCache.size > 500) articleCache.delete(articleCache.keys().next().value);
    sendJSON(res, 200, c, 'public, max-age=3600');
  }catch(e){ sendJSON(res, 200, {text: '', image: ''}); }
}

/* ---------- static files ---------- */
const MIME = {'.html': 'text/html; charset=utf-8', '.js': 'text/javascript; charset=utf-8', '.css': 'text/css; charset=utf-8', '.svg': 'image/svg+xml', '.png': 'image/png', '.jpg': 'image/jpeg', '.webp': 'image/webp', '.ico': 'image/x-icon', '.json': 'application/json', '.webmanifest': 'application/manifest+json'};
/* =====================================================================
   MARKET PRICES (बाजारभाव) — Agmarknet daily mandi prices via data.gov.in
   Needs a free key: DATA_GOV_API_KEY (data.gov.in → My Account → API key)
   ===================================================================== */
const DG_KEY = (process.env.DATA_GOV_API_KEY || '').trim();
const DG_BASE = (process.env.DATA_GOV_BASE_URL || 'https://api.data.gov.in').replace(/\/$/, '');
const DG_TODAY = '9ef84268-d588-465a-a308-a864a43d0070';          /* Current daily price of various commodities from various markets (Mandi) */
const DG_HIST = '35985678-0d79-46b4-9ed6-6f13308a1d24';           /* Variety-wise daily market prices (history, for the 7-day trend) */
const COMMODITY = {
  rice: ['Paddy(Dhan)(Common)', 'Rice'], wheat: ['Wheat'], jowar: ['Jowar(Sorghum)'], bajra: ['Bajra(Pearl Millet/Cumbu)'], maize: ['Maize'], ragi: ['Ragi (Finger Millet)'],
  tur: ['Arhar (Tur/Red Gram)(Whole)'], chana: ['Bengal Gram(Gram)(Whole)'], moong: ['Green Gram (Moong)(Whole)'], urad: ['Black Gram (Urd Beans)(Whole)'], soybean: ['Soyabean'],
  groundnut: ['Groundnut'], mustard: ['Mustard'], sunflower: ['Sunflower'], cotton: ['Cotton'], sugarcane: ['Sugarcane'], turmeric: ['Turmeric'], onion: ['Onion'], tomato: ['Tomato'],
  potato: ['Potato'], brinjal: ['Brinjal'], chilli: ['Green Chilli', 'Dry Chillies'], okra: ['Bhindi(Ladies Finger)'], banana: ['Banana', 'Banana - Green'], pomegranate: ['Pomegranate'],
  matki: ['Moath Dal'], chavali: ['Cowpea(Lobia/Karamani)', 'Cowpea (Veg)'], kulith: ['Kulthi(Horse Gram)'], masoor: ['Lentil (Masur)(Whole)'], safflower: ['Safflower'],
  sesame: ['Sesamum(Sesame,Gingelly,Til)'], niger: ['Niger Seed (Ramtil)'], linseed: ['Linseed'], castor: ['Castor Seed'], betel: ['Betal Leaves'], arecanut: ['Arecanut(Betelnut/Supari)'],
  garlic: ['Garlic'], ginger: ['Ginger(Green)', 'Ginger(Dry)'], blackpepper: ['Black pepper'], cabbage: ['Cabbage'], cauliflower: ['Cauliflower'], capsicum: ['Capsicum'],
  cucumber: ['Cucumbar(Kheera)'], bottlegourd: ['Bottle gourd'], bittergourd: ['Bitter gourd'], ridgegourd: ['Ridgeguard(Tori)'], spongegourd: ['Sponge gourd'], snakegourd: ['Snakeguard'],
  pumpkin: ['Pumpkin'], ivygourd: ['Little gourd (Kundru)'], drumstick: ['Drumstick'], clusterbean: ['Cluster beans'], frenchbean: ['French Beans (Frasbean)'], ghevada: ['Indian Beans (Seam)'],
  peas: ['Green Peas', 'Peas Wet'], carrot: ['Carrot'], radish: ['Raddish'], beetroot: ['Beetroot'], sweetpotato: ['Sweet Potato'], colocasia: ['Colacasia'], suran: ['Elephant Yam (Suran)'],
  methi: ['Methi(Leaves)'], palak: ['Spinach'], kothimbir: ['Coriander(Leaves)'], lalmath: ['Amaranthus'], mint: ['Mint(Pudina)'], curryleaf: ['Curry Leaf'],
  mango: ['Mango', 'Mango (Raw-Ripe)'], lime: ['Lime', 'Lemon'], chiku: ['Chikoos(Sapota)'], guava: ['Guava'], custardapple: ['Custard Apple (Sharifa)'], grapes: ['Grapes'], orange: ['Orange'],
  mosambi: ['Mousambi(Sweet Lime)'], fig: ['Fig(Anjura/Anjeer)'], coconut: ['Coconut'], jackfruit: ['Jack Fruit'], ber: ['Ber(Zizyphus/Borehannu)'], amla: ['Amla(Nelli Kai)'],
  tamarind: ['Tamarind Fruit'], watermelon: ['Water Melon'], muskmelon: ['Karbuja(Musk Melon)'], marigold: ['Marigold(Calcutta)', 'Marigold(loose)'], rose: ['Rose(Loose))'],
  shevanti: ['Chrysanthemum(Loose)'], tuberose: ['Tube Rose(Loose)'], mogra: ['Jasmine'], aster: ['Aster']
};
const mandiCache = new Map();
function dmy2iso(s){ const m = String(s || '').match(/^(\d{1,2})[\/-](\d{1,2})[\/-](\d{4})/); if(m) return m[3] + '-' + m[2].padStart(2, '0') + '-' + m[1].padStart(2, '0'); const m2 = String(s || '').match(/^(\d{4})-(\d{2})-(\d{2})/); return m2 ? m2[0] : ''; }
function kmBetween(a, b){ const R = 6371, r = Math.PI / 180, dLa = (b.lat - a.lat) * r, dLo = (b.lon - a.lon) * r; const x = Math.sin(dLa / 2) ** 2 + Math.cos(a.lat * r) * Math.cos(b.lat * r) * Math.sin(dLo / 2) ** 2; return 2 * R * Math.asin(Math.sqrt(x)); }
async function dgGet(resource, filters, limit){
  let u = DG_BASE + '/resource/' + resource + '?api-key=' + encodeURIComponent(DG_KEY) + '&format=json&limit=' + (limit || 1000);
  Object.keys(filters).forEach(function(k){ u += '&filters[' + encodeURIComponent(k) + ']=' + encodeURIComponent(filters[k]); });
  const r = await fetch(u, {headers: {'User-Agent': UA, 'Accept': 'application/json'}, signal: AbortSignal.timeout(15000)});
  const txt = await r.text(); let j = {}; try{ j = JSON.parse(txt); }catch(e){}
  if(!r.ok){ const err = new Error('data.gov.in HTTP ' + r.status + ' ' + (j.message || txt.slice(0, 120))); err.status = r.status; throw err; }
  return j.records || [];
}
function normRec(x){
  const g = function(){ for(let i = 0; i < arguments.length; i++){ const v = x[arguments[i]]; if(v != null && v !== '') return v; } return ''; };
  return {state: g('state', 'State'), district: g('district', 'District'), market: String(g('market', 'Market')).trim(), commodity: g('commodity', 'Commodity'), variety: g('variety', 'Variety'), grade: g('grade', 'Grade'),
    date: dmy2iso(g('arrival_date', 'Arrival_Date')), min: +g('min_price', 'Min_Price') || 0, max: +g('max_price', 'Max_Price') || 0, modal: +g('modal_price', 'Modal_Price') || 0};
}
function cleanMarket(m){ return String(m).replace(/\(.*?\)/g, ' ').replace(/\b(APMC|A\.P\.M\.C|Market|Yard|Mandi|Sub Yard|F&V|Veg)\b/gi, ' ').replace(/\s+/g, ' ').trim(); }
/* ---- states next to each state (geography), and the spellings Agmarknet uses ---- */
const NEIGHBOURS = {
  'Maharashtra': ['Gujarat', 'Madhya Pradesh', 'Chhattisgarh', 'Telangana', 'Karnataka', 'Goa'],
  'Gujarat': ['Maharashtra', 'Madhya Pradesh', 'Rajasthan'], 'Madhya Pradesh': ['Maharashtra', 'Gujarat', 'Rajasthan', 'Uttar Pradesh', 'Chhattisgarh'],
  'Karnataka': ['Maharashtra', 'Goa', 'Telangana', 'Andhra Pradesh', 'Tamil Nadu', 'Kerala'], 'Telangana': ['Maharashtra', 'Karnataka', 'Andhra Pradesh', 'Chhattisgarh'],
  'Goa': ['Maharashtra', 'Karnataka'], 'Chhattisgarh': ['Maharashtra', 'Madhya Pradesh', 'Telangana', 'Odisha', 'Jharkhand', 'Uttar Pradesh', 'Andhra Pradesh'],
  'Rajasthan': ['Gujarat', 'Madhya Pradesh', 'Uttar Pradesh', 'Haryana', 'Punjab'], 'Andhra Pradesh': ['Telangana', 'Karnataka', 'Tamil Nadu', 'Odisha', 'Chhattisgarh'],
  'Tamil Nadu': ['Karnataka', 'Kerala', 'Andhra Pradesh'], 'Kerala': ['Karnataka', 'Tamil Nadu'], 'Uttar Pradesh': ['Madhya Pradesh', 'Rajasthan', 'Haryana', 'Bihar', 'Uttarakhand', 'Chhattisgarh', 'Jharkhand', 'Delhi'],
  'Punjab': ['Haryana', 'Rajasthan', 'Himachal Pradesh'], 'Haryana': ['Punjab', 'Rajasthan', 'Uttar Pradesh', 'Delhi', 'Himachal Pradesh'], 'Bihar': ['Uttar Pradesh', 'Jharkhand', 'West Bengal'],
  'Odisha': ['Chhattisgarh', 'Andhra Pradesh', 'Jharkhand', 'West Bengal'], 'West Bengal': ['Odisha', 'Jharkhand', 'Bihar'], 'Jharkhand': ['Bihar', 'West Bengal', 'Odisha', 'Chhattisgarh', 'Uttar Pradesh']
};
const AGM_STATE = {'Chhattisgarh': ['Chhattisgarh', 'Chattisgarh'], 'Uttarakhand': ['Uttarakhand', 'Uttrakhand'], 'Puducherry': ['Puducherry', 'Pondicherry'], 'Odisha': ['Odisha', 'Orissa']};
function stateNames(st){ return AGM_STATE[st] || [st]; }
function pad2(n){ return String(n).padStart(2, '0'); }
function nk(s){ return String(s || '').toLowerCase().normalize('NFKD').replace(/[^a-z]/g, ''); }
function sameName(a, b){ a = nk(a); b = nk(b); if(!a || !b) return false; return a === b || a.indexOf(b) === 0 || b.indexOf(a) === 0 || (a.length > 4 && b.length > 4 && a.slice(0, 5) === b.slice(0, 5)); }

/* ---- place search (Open-Meteo geocoding, India only) ---- */
const placeCache = new Map();
async function placeSearch(name){
  const key = nk(name); if(!key) return [];
  if(placeCache.has(key)) return placeCache.get(key);
  let list = [];
  try{ const j = JSON.parse(await getText(GEO_BASE + '/v1/search?count=10&language=en&format=json&countryCode=IN&name=' + encodeURIComponent(name))); list = j.results || []; }catch(e){ list = []; }
  placeCache.set(key, list); if(placeCache.size > 5000) placeCache.delete(placeCache.keys().next().value);
  return list;
}
const distCache = new Map();
async function districtPoint(district, state){
  const key = nk(district) + '|' + nk(state); if(distCache.has(key)) return distCache.get(key);
  const list = await placeSearch(district);
  const inState = list.filter(function(r){ return sameName(r.admin1, state); });
  const best = inState.find(function(r){ return sameName(r.admin2, district) || sameName(r.name, district); }) || inState[0] || null;
  const p = best ? {lat: best.latitude, lon: best.longitude} : null;
  distCache.set(key, p); if(distCache.size > 3000) distCache.delete(distCache.keys().next().value); return p;
}
/* A mandi's position: its own town when we can match it to the right district, otherwise the district centre (approximate). */
const mktCache = new Map();
const MKT_WORDS = /\b(APMC|A\.?P\.?M\.?C\.?|Market|Yard|Mandi|Main|Sub|Krushi|Utpanna|Bazar|Samiti|F\s*&\s*V|Veg|Fruit|Fruits|Vegetable|Onion|Cotton|Grain|Kanda|New|Old)\b/gi;
async function marketPoint(m){
  const key = nk(m.market) + '|' + nk(m.district) + '|' + nk(m.state);
  if(mktCache.has(key)) return mktCache.get(key);
  const hq = await districtPoint(m.district, m.state);
  const raw = String(m.market), par = (raw.match(/\(([^)]+)\)/) || [])[1];
  const cands = [];
  if(par) cands.push(par);
  cands.push(raw.replace(/\(.*?\)/g, ' '));
  let out = null;
  for(const c0 of cands){
    const c = c0.replace(MKT_WORDS, ' ').replace(/[^A-Za-z\s.-]/g, ' ').replace(/\s+/g, ' ').trim();
    if(c.length < 3) continue;
    const list = (await placeSearch(c)).filter(function(r){ return sameName(r.admin1, m.state); });
    const hit = list.find(function(r){ return sameName(r.admin2, m.district) || sameName(r.admin3, m.district); }) ||
                (hq ? list.find(function(r){ return kmBetween(hq, {lat: r.latitude, lon: r.longitude}) < 75; }) : null);
    if(hit){ out = {lat: hit.latitude, lon: hit.longitude, exact: true, town: hit.name, taluka: hit.admin3 || ''}; break; }
  }
  if(!out && hq) out = {lat: hq.lat, lon: hq.lon, exact: false};
  mktCache.set(key, out); if(mktCache.size > 8000) mktCache.delete(mktCache.keys().next().value);
  return out;
}

/* ---- one state's prices for one crop: today + the last 7 days (cached 30 min) ---- */
async function stateBase(crop, state){
  const key = crop + '|' + state, hit = mandiCache.get(key);
  if(hit && Date.now() - hit.at < 30 * 60000) return hit;
  const names = COMMODITY[crop];
  let recs = [], commodity = names[0], stName = state;
  outer: for(const sn of stateNames(state)){
    for(const n of names){
      try{ recs = (await dgGet(DG_TODAY, {'state.keyword': sn, 'commodity': n})).map(normRec); }
      catch(e){ if(e.status === 401 || e.status === 403){ const er = new Error('bad_key'); er.code = 'bad_key'; throw er; } recs = []; }
      if(recs.length){ commodity = n; stName = sn; break outer; }
    }
  }
  /* history: "Variety-wise Daily Market Prices" — filter names are case-sensitive (State, Commodity, Arrival_Date) */
  let hist = [];
  const days = [];
  for(let i = 1; i <= 8; i++){ const d = new Date(Date.now() + 5.5 * 3600000 - i * 86400000); days.push(d); }
  const fmts = [function(d){ return pad2(d.getUTCDate()) + '/' + pad2(d.getUTCMonth() + 1) + '/' + d.getUTCFullYear(); }, function(d){ return pad2(d.getUTCDate()) + '-' + pad2(d.getUTCMonth() + 1) + '-' + d.getUTCFullYear(); }];
  let fmt = null;
  for(const f of fmts){
    for(const d of days.slice(0, 3)){
      let r = []; try{ r = await dgGet(DG_HIST, {'State': stName, 'Commodity': commodity, 'Arrival_Date': f(d)}, 1000); }catch(e){ r = []; }
      if(r.length){ fmt = f; hist = hist.concat(r.map(normRec)); break; }
    }
    if(fmt) break;
  }
  if(fmt){
    const done = new Set(hist.map(function(r){ return r.date; }));
    await pool(days.filter(function(d){ return !done.has(new Date(Date.UTC(d.getUTCFullYear(), d.getUTCMonth(), d.getUTCDate())).toISOString().slice(0, 10)); }), 3, async function(d){
      try{ const rows = (await dgGet(DG_HIST, {'State': stName, 'Commodity': commodity, 'Arrival_Date': fmt(d)}, 1000)).map(normRec); hist = hist.concat(rows); }catch(e){}
    });
  }
  const base = {at: Date.now(), commodity: commodity, state: state, recs: recs, hist: hist};
  mandiCache.set(key, base); if(mandiCache.size > 400) mandiCache.delete(mandiCache.keys().next().value);
  return base;
}
function median(list, f){ const v = list.map(f).filter(function(x){ return x > 0; }).sort(function(a, b){ return a - b; }); if(!v.length) return 0; const m = Math.floor(v.length / 2); return v.length % 2 ? v[m] : Math.round((v[m - 1] + v[m]) / 2); }

async function handleMandi(req, res){
  const q = new URL(req.url, 'http://x').searchParams;
  const crop = String(q.get('crop') || '').toLowerCase().replace(/[^a-z]/g, ''), state = String(q.get('state') || 'Maharashtra').slice(0, 60), district = String(q.get('district') || '').slice(0, 60);
  const near = q.get('near') === '1';
  if(q.get('crops') === '1') return sendJSON(res, 200, {crops: Object.keys(COMMODITY), key: !!DG_KEY}, 'public, max-age=3600');
  if(!DG_KEY) return sendJSON(res, 503, {error: 'unavailable', code: 'no_key'});
  if(!COMMODITY[crop]) return sendJSON(res, 400, {error: 'no_crop', code: 'no_crop'});
  const states = [state].concat(near ? (NEIGHBOURS[state] || []) : []);
  let bases;
  try{ bases = await Promise.all(states.map(function(st){ return stateBase(crop, st).catch(function(e){ if(e.code === 'bad_key') throw e; return {recs: [], hist: [], state: st, at: Date.now()}; }); })); }
  catch(e){ return sendJSON(res, 502, {error: 'unavailable', code: 'bad_key'}); }

  const cut = new Date(Date.now() + 5.5 * 3600000 - 10 * 86400000).toISOString().slice(0, 10);
  const byM = new Map();
  bases.forEach(function(b){ b.recs.concat(b.hist).forEach(function(r){ if(!r.market || !(r.modal > 0) || !r.date) return; const k = nk(r.market) + '|' + nk(r.district); if(!byM.has(k)) byM.set(k, []); byM.get(k).push(r); }); });
  let markets = [];
  byM.forEach(function(rs){
    const days = new Map();
    rs.forEach(function(r){ if(!days.has(r.date)) days.set(r.date, new Map()); days.get(r.date).set(nk(r.variety) + '|' + nk(r.grade), r); });   /* same row from both datasets counted once */
    const ds = Array.from(days.keys()).sort(), last = ds[ds.length - 1];
    if(!last || last < cut) return;
    const today = Array.from(days.get(last).values());
    const prevD = ds[ds.length - 2], prevRows = prevD ? Array.from(days.get(prevD).values()) : [];
    const r0 = today[0];
    markets.push({
      market: r0.market, district: r0.district, state: r0.state, date: last,
      modal: median(today, function(r){ return r.modal; }), min: Math.min.apply(null, today.map(function(r){ return r.min || r.modal; })), max: Math.max.apply(null, today.map(function(r){ return r.max || r.modal; })),
      varieties: today.map(function(r){ return {variety: r.variety, grade: r.grade, min: r.min, max: r.max, modal: r.modal}; }).sort(function(a, b){ return b.modal - a.modal; }),
      prev: prevRows.length ? median(prevRows, function(r){ return r.modal; }) : null, prevDate: prevD || null,
      trend: ds.slice(-8).map(function(d){ return {d: d, p: median(Array.from(days.get(d).values()), function(r){ return r.modal; })}; })
    });
  });
  /* distance from the farmer (or from the chosen district) */
  let me = null; const lat = parseFloat(q.get('lat')), lon = parseFloat(q.get('lon'));
  if(isFinite(lat) && isFinite(lon)) me = {lat: lat, lon: lon}; else if(district){ me = await districtPoint(district, state).catch(function(){ return null; }); }
  await pool(markets, 6, async function(m){
    const p = await marketPoint(m).catch(function(){ return null; });
    if(p){ m.exact = p.exact; if(p.taluka) m.taluka = p.taluka; if(me) m.km = Math.round(kmBetween(me, p)); }
  });
  markets.sort(function(a, b){ return (a.km == null ? 1e9 : a.km) - (b.km == null ? 1e9 : b.km) || b.date.localeCompare(a.date); });
  const latest = markets.reduce(function(a, m){ return m.date > a ? m.date : a; }, '');
  sendJSON(res, 200, {crop: crop, commodity: (bases[0] || {}).commodity || COMMODITY[crop][0], state: state, states: states, near: near, at: Math.min.apply(null, bases.map(function(b){ return b.at || Date.now(); })), latest: latest, located: !!me, markets: markets.slice(0, 120)},
    ON_VERCEL ? 'public, s-maxage=1800, stale-while-revalidate=3600' : 'no-store');
}

/* =====================================================================
   योजना (SCHEMES) — live search of official sources with Gemini + Google Search.
   Every answer carries the web pages it was built from. If live search is not
   available on this key, the answer is marked "not live-checked".
   ===================================================================== */
const schemeCache = new Map();
const OFFICIAL_HOST = /(^|\.)(gov\.in|nic\.in|india\.gov\.in|myscheme\.gov\.in|mygov\.in|nabard\.org|rbi\.org\.in|sbi\.co\.in|agricoop\.nic\.in|icar\.org\.in|ac\.in)$/i;
function officialUrl(u){ try{ const x = new URL(String(u)); return /^https?:$/.test(x.protocol) && OFFICIAL_HOST.test(x.hostname) ? x.href : ''; }catch(e){ return ''; } }
function extractJSON(t){
  t = String(t || '');
  const f = t.match(/```(?:json)?\s*([\s\S]*?)```/); if(f) t = f[1];
  const a = t.indexOf('{'), b = t.lastIndexOf('}'); if(a < 0 || b < a) return null;
  try{ return JSON.parse(t.slice(a, b + 1)); }catch(e){ return null; }
}
async function geminiSearchOnce(model, key, system, prompt, tools, noThinking){
  const payload = {contents: [{role: 'user', parts: [{text: prompt}]}], systemInstruction: {parts: [{text: system}]}, generationConfig: generationConfig(model, 'search', false, null, noThinking)};
  if(tools) payload.tools = [{google_search: {}}];
  const r = await fetch(GEMINI_BASE + '/v1beta/models/' + model + ':generateContent', {method: 'POST', headers: {'Content-Type': 'application/json', 'x-goog-api-key': key}, body: JSON.stringify(payload), signal: AbortSignal.timeout(firstByteMs('search', false))});
  const txt = await r.text();
  if(!r.ok){ const e = upstreamError('gemini', r.status, txt, model); e.raw = txt; e.noThinking = r.status === 400 && /thinking/i.test(txt); throw e; }
  const j = JSON.parse(txt), c = (j.candidates || [])[0] || {};
  const text = ((c.content || {}).parts || []).filter(function(p){ return p.text && !p.thought; }).map(function(p){ return p.text; }).join('');
  const gm = c.groundingMetadata || {};
  const sources = (gm.groundingChunks || []).map(function(g){ return g.web ? {url: g.web.uri, title: g.web.title || ''} : null; }).filter(Boolean);
  return {text: text, sources: sources, queries: gm.webSearchQueries || [], model: model};
}
async function geminiSearch(system, prompt){
  if(!GEMINI_KEYS.length){ const e = new Error('no_gemini'); e.code = 'no_gemini'; throw e; }
  const models = (await listGeminiModels()).filter(function(m){ return !badModels.has(m); });
  const order = models.filter(function(m){ return !/lite/.test(m); }).concat(models.filter(function(m){ return /lite/.test(m); }));
  let lastErr = null, searchRefused = 0;
  for(const model of order){
    for(const key of GEMINI_KEYS.filter(function(k){ return !badKeys.has(k); })){
      try{ return await geminiSearchOnce(model, key, system, prompt, true); }
      catch(e){
        if(e.noThinking){ try{ return await geminiSearchOnce(model, key, system, prompt, true, true); }catch(e2){ e = e2; } }
        lastErr = e; if(e.status === 400 || e.status === 403) searchRefused++; if(e.status === 404) break;
      }
    }
  }
  const e = lastErr || new Error('search failed'); e.searchRefused = searchRefused > 0; throw e;
}
async function plainAI(system, prompt){
  let out = '';
  const body = {system: system, messages: [{role: 'user', content: prompt}], task: 'guide'};
  const state = {t0: Date.now()};
  const providers = [];
  if(GEMINI_KEYS.length) providers.push(geminiProvider);
  BACKUPS.forEach(function(bk){ providers.push(function(b, d, st){ return openaiProvider(b, d, st, bk); }); });
  let last = null;
  for(const fn of providers){ out = ''; try{ await fn(body, function(t){ out += t; }, state); if(out) return out; }catch(e){ last = e; } }
  throw last || new Error('AI not available');
}
const LANGNAME = {mr: 'Marathi (मराठी)', hi: 'Hindi (हिंदी)', en: 'English'};
async function handleSchemes(req, res){
  let body; try{ body = JSON.parse(await readBody(req, 20000) || '{}'); }catch(e){ return sendJSON(res, 400, {error: 'bad request'}); }
  if(body.mode === 'updates') return schemeUpdates(body, res);
  const p = body.profile || {}, lang = LANGNAME[body.lang] ? body.lang : 'mr';
  const clean = function(v, n){ return String(v == null ? '' : v).replace(/[<>{}`]/g, '').slice(0, n || 80); };
  const prof = {
    state: clean(p.state) || 'Maharashtra', district: clean(p.district), taluka: clean(p.taluka), landAcres: Math.max(0, Math.min(1000, +p.land || 0)),
    ownership: clean(p.own), category: clean(p.cat), gender: clean(p.gender), age: Math.max(0, Math.min(110, +p.age || 0)),
    crops: (Array.isArray(p.crops) ? p.crops : []).slice(0, 12).map(function(x){ return clean(x, 40); }), irrigation: clean(p.irr),
    farmerId: clean(p.fid), kcc: clean(p.kcc), aadhaarBank: clean(p.bank), income: clean(p.income), interests: (Array.isArray(p.need) ? p.need : []).slice(0, 12).map(function(x){ return clean(x, 40); }),
    already: clean(p.already, 300), livestock: clean(p.stock, 120)
  };
  const today = new Date(Date.now() + 5.5 * 3600000).toISOString().slice(0, 10);
  const ckey = require('crypto').createHash('sha1').update(JSON.stringify([prof, lang, today])).digest('hex');
  const hit = schemeCache.get(ckey);
  if(hit && Date.now() - hit.at < 12 * 3600000) return sendJSON(res, 200, Object.assign({cached: true}, hit.data));

  const system = 'You are a careful Indian government-schemes adviser for farmers. Today is ' + today + '. Use Google Search to check CURRENT official information ' +
    '(myscheme.gov.in, pmkisan.gov.in, pmfby.gov.in, agriwelfare.gov.in, mahadbt.maharashtra.gov.in, krishi.maharashtra.gov.in, the state agriculture department, NABARD, banks for KCC). ' +
    'Never invent amounts, dates, fees, links or rules. If something is not stated in an official or reliable source, write exactly "' + (lang === 'en' ? 'Not stated officially' : lang === 'hi' ? 'आधिकारिक रूप से उपलब्ध नहीं' : 'अधिकृत माहिती उपलब्ध नाही') + '". ' +
    'Prefer schemes that are open now or run every season. Mark closed/ended schemes as such. Write all text values in ' + LANGNAME[lang] + ' (keep scheme official names also in English in brackets).';
  const prompt = 'Farmer profile (JSON): ' + JSON.stringify(prof) + '\n\n' +
    'Find the government schemes (central + ' + prof.state + ' state) this farmer is eligible for or likely eligible for — farming, irrigation, machinery, insurance, credit, income support, horticulture, livestock, solar pump, storage, organic, as relevant to the profile. ' +
    'Give 6 to 12 schemes, best match first. For each, check the eligibility rules against the profile and say clearly why it matches or what must be checked.\n\n' +
    'Reply ONLY with JSON in this shape:\n' +
    '{"schemes":[{"name":"","name_en":"","level":"central|state","dept":"","status":"open|seasonal|closed|unknown","match":"eligible|likely|check","why":"","benefit":"","amount":"","documents":[""],"steps":[""],"apply_where":"","apply_link":"https://...","time":"","cost":"","deadline":"","helpline":"","notes":""}],' +
    '"common_documents":[""],"tips":[""]}\n' +
    'Rules: "amount" = exact official subsidy/benefit amount or % with cap; "time" = how long approval/payment usually takes as officially stated; "cost" = application fee or CSC charge (say free if officially free); "apply_link" must be an official page you found.';
  let out = null, grounded = false, sources = [], queries = [], note = '';
  try{
    const r = await geminiSearch(system, prompt);
    out = extractJSON(r.text); sources = r.sources; queries = r.queries; grounded = sources.length > 0;
    if(!out) throw new Error('bad_json');
  }catch(e){
    console.warn('[ankurit] schemes live search failed:', e.message);
    note = e.code === 'no_gemini' ? 'no_gemini' : (e.searchRefused ? 'search_off' : 'search_failed');
    try{ out = extractJSON(await plainAI(system.replace('Use Google Search to check', 'Use your best knowledge of'), prompt)); }catch(e2){ out = null; }
    if(!out) return sendJSON(res, 502, {error: 'ai_failed', code: 'ai_failed'});
  }
  const schemes = (Array.isArray(out.schemes) ? out.schemes : []).slice(0, 14).map(function(s){
    const arr = function(v){ return (Array.isArray(v) ? v : (v ? [v] : [])).map(function(x){ return String(x).slice(0, 300); }).filter(Boolean).slice(0, 20); };
    const str = function(v, n){ return String(v == null ? '' : v).slice(0, n || 600); };
    return {name: str(s.name, 160), name_en: str(s.name_en, 160), level: /state/i.test(s.level) ? 'state' : 'central', dept: str(s.dept, 160),
      status: ['open', 'seasonal', 'closed'].indexOf(s.status) > -1 ? s.status : 'unknown', match: ['eligible', 'likely', 'check'].indexOf(s.match) > -1 ? s.match : 'check',
      why: str(s.why), benefit: str(s.benefit), amount: str(s.amount, 300), documents: arr(s.documents), steps: arr(s.steps), apply_where: str(s.apply_where, 300),
      apply_link: officialUrl(s.apply_link), time: str(s.time, 200), cost: str(s.cost, 200), deadline: str(s.deadline, 200), helpline: str(s.helpline, 120), notes: str(s.notes)};
  }).filter(function(s){ return s.name; });
  const data = {date: today, grounded: grounded, note: note, schemes: schemes,
    common_documents: (out.common_documents || []).slice(0, 15).map(String), tips: (out.tips || []).slice(0, 8).map(String),
    sources: sources.slice(0, 20), queries: queries.slice(0, 10)};
  if(schemes.length) schemeCache.set(ckey, {at: Date.now(), data: data});
  if(schemeCache.size > 300) schemeCache.delete(schemeCache.keys().next().value);
  sendJSON(res, 200, data);
}

/* New / upcoming schemes feed (योजना अपडेट). Only answered from a live Google Search — never from memory,
   because "new" information cannot come from a model's training data. */
const updCache = new Map();
async function schemeUpdates(body, res){
  const lang = LANGNAME[body.lang] ? body.lang : 'mr';
  const state = String(body.state || 'Maharashtra').replace(/[<>{}`]/g, '').slice(0, 60) || 'Maharashtra';
  const today = new Date(Date.now() + 5.5 * 3600000).toISOString().slice(0, 10);
  const ckey = [state, lang, today].join('|'), hit = updCache.get(ckey);
  if(hit && Date.now() - hit.at < 8 * 3600000) return sendJSON(res, 200, Object.assign({cached: true}, hit.data));
  const system = 'You report agriculture scheme news for Indian farmers. Today is ' + today + '. Use Google Search and rely on official sources first ' +
    '(pib.gov.in, agriwelfare.gov.in, myscheme.gov.in, pmkisan.gov.in, pmfby.gov.in, the ' + state + ' agriculture department, mahadbt.maharashtra.gov.in, state government resolutions), then reliable newspapers. ' +
    'Never invent schemes, amounts, dates or links. Write all text values in ' + LANGNAME[lang] + ' (keep official scheme names also in English in brackets).';
  const prompt = 'List what is NEW for farmers in schemes during roughly the last 60 days, for central government and ' + state + ': newly announced schemes, schemes whose application window just opened or opens soon, approaching deadlines, increased benefit amounts, and new instalment dates. ' +
    'Give 4 to 10 items, most useful and most recent first. Skip anything you could not confirm from a source.\n' +
    'Reply ONLY with JSON: {"updates":[{"title":"","name_en":"","kind":"new|open|upcoming|deadline|change|instalment","level":"central|state","what":"<2 short sentences: what changed and who benefits>","date":"<announcement or key date as written in the source>","deadline":"","benefit":"","link":"https://..."}]}';
  try{
    const r = await geminiSearch(system, prompt);
    const out = extractJSON(r.text) || {};
    if(!r.sources.length) throw Object.assign(new Error('no sources'), {searchRefused: true});
    const kinds = ['new', 'open', 'upcoming', 'deadline', 'change', 'instalment'];
    const str = function(v, n){ return String(v == null ? '' : v).slice(0, n || 400); };
    const updates = (Array.isArray(out.updates) ? out.updates : []).slice(0, 12).map(function(u){
      return {title: str(u.title, 180), name_en: str(u.name_en, 160), kind: kinds.indexOf(u.kind) > -1 ? u.kind : 'new', level: /state/i.test(u.level) ? 'state' : 'central',
        what: str(u.what, 500), date: str(u.date, 80), deadline: str(u.deadline, 120), benefit: str(u.benefit, 240), link: officialUrl(u.link)};
    }).filter(function(u){ return u.title; });
    const data = {date: today, state: state, grounded: true, updates: updates, sources: r.sources.slice(0, 16)};
    if(updates.length) updCache.set(ckey, {at: Date.now(), data: data});
    if(updCache.size > 100) updCache.delete(updCache.keys().next().value);
    return sendJSON(res, 200, data);
  }catch(e){
    console.warn('[ankurit] scheme updates failed:', e.message);
    return sendJSON(res, 200, {date: today, state: state, grounded: false, updates: [], note: e.code === 'no_gemini' ? 'no_gemini' : (e.searchRefused ? 'search_off' : 'search_failed')});
  }
}

/* =====================================================================
   औषध व खत तपासणी — pesticide & fertiliser check.
   GET /api/input?mode=info&q=&tech=&crop=&cropn=&lang=   → everything about the product (Google-checked AI) + fixed-list checks
   GET /api/input?mode=prices&q=&tech=&kind=               → online SELLING prices verified on each shop's own page (lib/prices.js)
   On Vercel /api/input is served by the api/schemes.js function (vercel.json rewrite) — the Hobby plan allows only 12 functions.
   ===================================================================== */
const AGRI = require('./lib/agri-inputs'), PRICES = require('./lib/prices');
const infoCache = new Map(), priceCache = new Map();
function cacheGet(m, k, ttl){ const h = m.get(k); return h && Date.now() - h.at < ttl ? h.data : null; }
function cacheSet(m, k, v){ m.set(k, {at: Date.now(), data: v}); if(m.size > 400) m.delete(m.keys().next().value); }
function istToday(){ return new Date(Date.now() + 5.5 * 3600000).toISOString().slice(0, 10); }
function qclean(v, n){ return String(v == null ? '' : v).replace(/[<>{}`\\]/g, ' ').replace(/\s+/g, ' ').trim().slice(0, n || 120); }
const CATS = ['insecticide', 'fungicide', 'herbicide', 'acaricide', 'nematicide', 'bactericide', 'pgr', 'bio-pesticide', 'fertilizer', 'bio-fertilizer', 'micronutrient', 'other'];
function cleanInfo(o){
  o = o && typeof o === 'object' ? o : {};
  const str = function(v, n){ return String(v == null ? '' : (typeof v === 'object' ? '' : v)).trim().slice(0, n || 400); };
  const arr = function(v, n, len){ return (Array.isArray(v) ? v : (v ? [v] : [])).map(function(x){ return str(x, len || 300); }).filter(Boolean).slice(0, n || 8); };
  const objs = function(v, n, fn){ return (Array.isArray(v) ? v : []).filter(function(x){ return x && typeof x === 'object'; }).slice(0, n).map(fn); };
  const c = o.for_my_crop && typeof o.for_my_crop === 'object' ? o.for_my_crop : {}, f = o.fertilizer && typeof o.fertilizer === 'object' ? o.fertilizer : {};
  const kind = ['pesticide', 'fertilizer', 'bio', 'pgr', 'other'].indexOf(o.kind) > -1 ? o.kind : 'other';
  return {found: o.found !== false, kind: kind, product: str(o.product, 120), product_en: str(o.product_en, 120), company: str(o.company, 120), technical: str(o.technical, 200),
    category: CATS.indexOf(String(o.category || '').toLowerCase()) > -1 ? String(o.category).toLowerCase() : '', formulation: str(o.formulation, 60),
    toxicity: ['red', 'yellow', 'blue', 'green'].indexOf(String(o.toxicity || '').toLowerCase()) > -1 ? String(o.toxicity).toLowerCase() : '',
    summary: str(o.summary, 700), how_it_works: str(o.how_it_works, 500),
    for_my_crop: {approved: c.approved === true ? true : (c.approved === false ? false : null), pests: arr(c.pests, 8, 120), dose_per_acre: str(c.dose_per_acre, 120), dose_per_pump: str(c.dose_per_pump, 120),
      water_per_acre: str(c.water_per_acre, 80), phi_days: str(c.phi_days, 60), max_sprays: str(c.max_sprays, 60), interval_days: str(c.interval_days, 60), stage: str(c.stage, 200), source: str(c.source, 160)},
    targets: objs(o.targets, 8, function(x){ return {crop: str(x.crop, 60), pests: arr(x.pests, 6, 100), dose_per_acre: str(x.dose_per_acre, 100), phi_days: str(x.phi_days, 40)}; }).filter(function(x){ return x.crop; }),
    how_to_use: arr(o.how_to_use, 8), best_time: str(o.best_time, 300), dont_mix: arr(o.dont_mix, 6, 160), compatible: arr(o.compatible, 6, 160),
    safety: arr(o.safety, 8), first_aid: str(o.first_aid, 500), antidote: str(o.antidote, 300), bees_fish: str(o.bees_fish, 300), storage: str(o.storage, 400), genuine_check: arr(o.genuine_check, 6),
    same_ingredient_brands: objs(o.same_ingredient_brands, 8, function(x){ return {brand: str(x.brand, 80), company: str(x.company, 80)}; }).filter(function(x){ return x.brand; }),
    alternatives: objs(o.alternatives, 6, function(x){ return {name: str(x.name, 100), technical: str(x.technical, 160), why: str(x.why, 300)}; }).filter(function(x){ return x.name; }),
    organic_options: objs(o.organic_options, 5, function(x){ return {name: str(x.name, 100), dose: str(x.dose, 160), why: str(x.why, 300)}; }).filter(function(x){ return x.name; }),
    fertilizer: {npk: str(f.npk, 40), nutrients: objs(f.nutrients, 10, function(x){ return {name: str(x.name, 40), pct: str(x.pct, 20)}; }).filter(function(x){ return x.name; }),
      type: str(f.type, 40), how_to_use: arr(f.how_to_use, 6), dose_for_crop: str(f.dose_for_crop, 300), dont_mix: arr(f.dont_mix, 6, 160)},
    best_choice: str(o.best_choice, 600), warnings: arr(o.warnings, 6)};
}
/* add the fixed-list facts: legal status in India, mode-of-action group, government price — these overrule the AI */
function enrichInfo(info, name, tech, cropId, lang){
  const techText = [info.technical, tech].filter(Boolean).join(' + ');
  /* what the label says wins over what the AI found; if they disagree the farmer is told */
  const labelActs = AGRI.detectActives(tech), aiActs = AGRI.detectActives(info.technical);
  const mismatch = labelActs.length > 0 && aiActs.length > 0 && !labelActs.some(function(a){ return aiActs.some(function(b){ return b.n === a.n; }); });
  const acts = labelActs.length ? labelActs : (aiActs.length ? aiActs : AGRI.detectActives(name));
  const legal = AGRI.legalCheck(techText || name, cropId, lang);
  const fert = (info.kind === 'fertilizer' || (!acts.length && AGRI.looksFertilizer(name + ' ' + techText))) && !acts.some(function(a){ return a.sys === 'IRAC' || a.sys === 'HRAC'; });
  if(fert && info.kind !== 'fertilizer') info.kind = 'fertilizer';
  info.alternatives.forEach(function(a){ const x = AGRI.detectActives(a.technical || a.name); a.groups = x.filter(function(y){ return y.group; }).map(function(y){ return y.sys + ' ' + y.group; }); });
  /* the government price is decided from what the farmer typed / the label says, so a wrong AI answer cannot hide it */
  const asked = name + ' ' + tech, askedPest = AGRI.detectActives(asked).some(function(a){ return a.sys === 'IRAC' || a.sys === 'HRAC' || (a.sys === 'FRAC' && a.n !== 'Sulphur'); });
  const govt = (!askedPest && AGRI.govtPrice(asked, lang)) || (fert ? AGRI.govtPrice(name + ' ' + techText + ' ' + info.product_en, lang) : null);
  if(govt && info.kind !== 'fertilizer' && !askedPest && !aiActs.length) info.kind = 'fertilizer';
  return {actives: acts.map(function(a){ return {name: a.n, pct: a.pct, moa: a.group ? {system: a.sys, group: a.group, name: a.gname} : null}; }), legal: legal, mismatch: mismatch, govt: govt};
}
async function handleInputInfo(qs, res){
  const name = qclean(qs.get('q')), tech = qclean(qs.get('tech'), 160), cropId = String(qs.get('crop') || '').replace(/[^a-z]/g, '').slice(0, 20), cropName = qclean(qs.get('cropn'), 60);
  const lang = LANGNAME[qs.get('lang')] ? qs.get('lang') : 'mr';
  if(name.length < 2 && tech.length < 2) return sendJSON(res, 400, {error: 'bad_request', code: 'bad_request'});
  const today = istToday(), ck = [name.toLowerCase(), tech.toLowerCase(), cropId, lang].join('|');
  const hit = cacheGet(infoCache, ck, 12 * 3600000);
  if(hit) return sendJSON(res, 200, Object.assign({cached: true}, hit), 'public, max-age=0, s-maxage=43200, stale-while-revalidate=86400');
  const system = 'You are an Indian agricultural input expert (agronomist and plant-protection officer) helping a small farmer. Today is ' + today + '. Use Google Search and prefer official sources: ' +
    'CIB&RC "Major uses of pesticides" (ppqs.gov.in), the product label / leaflet on the manufacturer\'s website, ICAR and state agricultural universities, Department of Fertilizers (fert.nic.in), PIB. ' +
    'Never invent doses, waiting periods, registration status or prices. If a value is not stated in a reliable source, leave it empty "". Doses per acre, and per 15-litre pump for sprays. ' +
    'PHI = days between the last spray and harvest. Write every text value in ' + LANGNAME[lang] + '; keep product names, technical names and units in English letters.';
  const prompt = 'TASK: INPUT_INFO\nPRODUCT: ' + name + '\nTECHNICAL (from the label, may be empty): ' + (tech || '-') + '\nCROP: ' + (cropName || 'not given') + '\n' +
    'Identify this product (if the name is only a technical name, describe that technical as sold in India). Tell the farmer everything important about it, then the best alternatives.\n' +
    'Reply ONLY with JSON:\n{"found":true,"kind":"pesticide|fertilizer|bio|pgr|other","product":"","product_en":"<brand name in English letters>","company":"","technical":"<technical with % and formulation, in English, e.g. Chlorantraniliprole 18.5% SC>",' +
    '"category":"insecticide|fungicide|herbicide|acaricide|nematicide|bactericide|pgr|bio-pesticide|fertilizer|bio-fertilizer|micronutrient|other","formulation":"","toxicity":"red|yellow|blue|green or empty",' +
    '"summary":"<3 short lines: what it is and what it is used for>","how_it_works":"<systemic or contact, how it works, 2 lines>",' +
    '"for_my_crop":{"approved":true,"pests":[""],"dose_per_acre":"","dose_per_pump":"","water_per_acre":"","phi_days":"","max_sprays":"","interval_days":"","stage":"","source":"<where this dose comes from>"},' +
    '"targets":[{"crop":"","pests":[""],"dose_per_acre":"","phi_days":""}],"how_to_use":[""],"best_time":"","dont_mix":[""],"compatible":[""],' +
    '"safety":[""],"first_aid":"","antidote":"","bees_fish":"","storage":"","genuine_check":[""],"same_ingredient_brands":[{"brand":"","company":""}],' +
    '"alternatives":[{"name":"","technical":"","why":""}],"organic_options":[{"name":"","dose":"","why":""}],' +
    '"fertilizer":{"npk":"","nutrients":[{"name":"","pct":""}],"type":"straight|complex|water-soluble|micronutrient|organic|bio|nano","how_to_use":[""],"dose_for_crop":"","dont_mix":[""]},' +
    '"best_choice":"<what is best for this farmer and why, 2-3 lines>","warnings":[""]}\n' +
    'Rules: "for_my_crop" only for the CROP above ("approved": false if this crop is not on the approved label, null if no crop or unknown). "targets": up to 6 crops from the label. ' +
    '"alternatives": 3 to 5 products with a DIFFERENT mode of action (for rotation) or a safer / better option for the same problem. "same_ingredient_brands": up to 6 other brands with the same technical and strength sold in India. ' +
    '"organic_options": 2 to 4 organic or biological options with dose. For a fertilizer fill "fertilizer" and leave the pesticide-only fields empty. If you cannot identify the product, set "found": false and say so in "summary".';
  let out = null, grounded = false, sources = [], note = '';
  try{
    const r = await geminiSearch(system, prompt);
    out = extractJSON(r.text); sources = r.sources; grounded = sources.length > 0;
    if(!out) throw new Error('bad_json');
  }catch(e){
    console.warn('[ankurit] input info live search failed:', e.message);
    note = e.code === 'no_gemini' ? 'no_gemini' : (e.searchRefused ? 'search_off' : 'search_failed');
    try{ out = extractJSON(await plainAI(system.replace('Use Google Search and prefer', 'Use your best knowledge of'), prompt)); }catch(e2){ out = null; }
  }
  const info = cleanInfo(out || {found: false});
  const extra = enrichInfo(info, name, tech, cropId, lang);
  const data = {date: today, ai: !!out, grounded: grounded, note: out ? note : 'ai_failed', info: info, actives: extra.actives, legal: extra.legal, govt: extra.govt, mismatch: extra.mismatch,
    sources: sources.filter(function(s){ return s && /^https?:\/\//.test(s.url); }).slice(0, 12)};
  if(!out && !extra.actives.length && !extra.govt) return sendJSON(res, 502, {error: 'ai_failed', code: 'ai_failed'});
  if(out && grounded) cacheSet(infoCache, ck, data);
  sendJSON(res, 200, data, grounded ? 'public, max-age=0, s-maxage=43200, stale-while-revalidate=86400' : 'no-store');
}
async function handleInputPrices(qs, res){
  const name = qclean(qs.get('q')), tech = qclean(qs.get('tech'), 160), kind = qs.get('kind') === 'fertilizer' ? 'fertilizer' : 'pesticide';
  if(name.length < 2 && tech.length < 2) return sendJSON(res, 400, {error: 'bad_request', code: 'bad_request'});
  const ck = [name.toLowerCase(), tech.toLowerCase(), kind].join('|'), hit = cacheGet(priceCache, ck, 6 * 3600000);
  if(hit) return sendJSON(res, 200, Object.assign({cached: true}, hit), 'public, max-age=0, s-maxage=21600, stale-while-revalidate=43200');
  const r = await PRICES.findPrices({q: name, tech: tech, kind: kind, grounded: GEMINI_KEYS.length ? geminiSearch : null, timeoutMs: PRICE_SEARCH_MS});
  if(!GEMINI_KEYS.length && !r.note) r.note = 'no_gemini';
  if(r.rows.length) cacheSet(priceCache, ck, r);
  sendJSON(res, 200, r, r.rows.length ? 'public, max-age=0, s-maxage=21600, stale-while-revalidate=43200' : 'no-store');
}
function handleInput(req, res){
  /* only this app's own pages may start a check (browsers send Sec-Fetch-Site) */
  if(String(req.headers['sec-fetch-site'] || '') === 'cross-site' || !originOk(req)) return sendJSON(res, 403, {code: 'forbidden'});
  const qs = new URL(req.url, 'http://x').searchParams, prices = qs.get('mode') === 'prices';
  if(!lim(req, prices ? 'inprice' : 'ininfo', prices ? 'prices' : 'check')) return sendJSON(res, 429, {error: 'rate_limited', code: 'rate_limited'});
  return (prices ? handleInputPrices : handleInputInfo)(qs, res).catch(function(e){ console.warn('[ankurit] input:', e && e.message); sendJSON(res, 502, {error: 'input_failed', code: 'ai_failed'}); });
}

const zlib = require('zlib'), zcache = new Map();
function serveStatic(req, res){
  let p;
  try{ p = decodeURIComponent(new URL(req.url, 'http://x').pathname); }catch(e){ res.writeHead(400); return res.end('Bad request'); }
  if(p === '/') p = '/index.html';
  const file = path.normalize(path.join(PUBLIC_DIR, p));
  if(!file.startsWith(PUBLIC_DIR)) { res.writeHead(403); return res.end('Forbidden'); }
  fs.stat(file, function(se, st){
  /* conditional requests: an unchanged file is answered with 304 and no body (like Vercel does) */
  const etag = !se && st.isFile() ? 'W/"' + st.size.toString(36) + '-' + Math.floor(st.mtimeMs).toString(36) + '"' : '';
  if(etag && String(req.headers['if-none-match'] || '').split(/\s*,\s*/).indexOf(etag) > -1){ res.writeHead(304, Object.assign({'ETag': etag, 'Cache-Control': /[?&]v=/.test(req.url) ? 'public, max-age=31536000, immutable' : 'no-cache'}, SEC_HEADERS)); return res.end(); }
  fs.readFile(file, function(e, data){
    if(!e){ const ext0 = path.extname(file); if(/^\.(html|js|css|json|svg|webmanifest|txt)$/.test(ext0) && data.length > 1024 && /\b(br|gzip)\b/.test(String(req.headers['accept-encoding'] || ''))){
      /* compress text files once and keep them in memory (self-hosting; Vercel compresses by itself) */
      const enc = /\bbr\b/.test(String(req.headers['accept-encoding'])) ? 'br' : 'gzip', ck = file + '|' + enc + '|' + data.length;
      let z = zcache.get(ck); if(!z){ z = enc === 'br' ? zlib.brotliCompressSync(data, {params: {[zlib.constants.BROTLI_PARAM_QUALITY]: 9}}) : zlib.gzipSync(data, {level: 9}); zcache.set(ck, z); if(zcache.size > 60) zcache.delete(zcache.keys().next().value); }
      res.writeHead(200, Object.assign({'ETag': etag, 'Content-Type': MIME[ext0] || 'application/octet-stream', 'Content-Encoding': enc, 'Vary': 'Accept-Encoding', 'Cache-Control': (ext0 === '.html' || ext0 === '.js' || ext0 === '.css' || ext0 === '.webmanifest' || p === '/sw.js') ? 'no-cache' : 'public, max-age=86400'}, SEC_HEADERS));
      return res.end(req.method === 'HEAD' ? undefined : z);
    } }
    if(e){ res.writeHead(404, Object.assign({'Content-Type': 'text/plain; charset=utf-8'}, SEC_HEADERS)); return res.end('Not found'); }
    const ext = path.extname(file);
    res.writeHead(200, Object.assign({'ETag': etag, 'Content-Type': MIME[ext] || 'application/octet-stream', 'Cache-Control': (ext === '.html' || ext === '.js' || ext === '.css' || ext === '.webmanifest' || p === '/sw.js') ? 'no-cache' : 'public, max-age=86400'}, SEC_HEADERS));
    res.end(req.method === 'HEAD' ? undefined : data);
  });
  });
}

function handler(req, res){
  /* Vercel (v9): every /api/ address is rewritten to one function as /api/<fn>?__path=<name>. If the platform hands the
     function its own path instead of the original one, put the original address back. */
  const fnp = req.url.match(/^\/api\/(?:node|rs)(?:\.js)?\?(?:.*&)?__path=([^&]*)/);
  if(fnp) req.url = '/api/' + decodeURIComponent(fnp[1]).replace(/^\/+/, '') + req.url.slice(req.url.indexOf('?')).replace(/([?&])__path=[^&]*&?/, '$1').replace(/[?&]$/, '');
  const url = req.url.split('?')[0];
  if(url === '/api/status' && req.method === 'GET'){
    return sendJSON(res, 200, {ai: ANY_AI, vision: GEMINI_KEYS.length > 0 || BACKUPS.some(function(b){ return b.vision; }), provider: GEMINI_KEYS.length ? 'gemini' : (BACKUPS[0] ? BACKUPS[0].name : 'none'), webSearch: WEB_SEARCH && GEMINI_KEYS.length > 0});
  }
  if(url === '/api/ai' && req.method === 'POST') return handleAI(req, res).catch(function(e){ console.warn('[ankurit] ai:', e.message); try{ if(res.headersSent){ res.write('data: ' + JSON.stringify({error: {code: 'upstream_error'}}) + '\n\n'); res.end(); } else sendJSON(res, 500, {code: 'upstream_error'}); }catch(_){} });
  if((url === '/api/input' || (url === '/api/schemes' && /[?&]__fn=input\b/.test(req.url))) && req.method === 'GET') return handleInput(req, res);
  if(url === '/api/schemes' && req.method === 'POST'){ if(!originOk(req)) return sendJSON(res, 403, {code: 'forbidden'}); if(!lim(req, 'schemes', 'schemes')) return sendJSON(res, 429, {error: 'rate_limited', code: 'rate_limited'}); return handleSchemes(req, res).catch(function(e){ console.warn('[ankurit] schemes:', e.message); sendJSON(res, 500, {error: 'server_error', code: 'server_error'}); }); }
  if(url === '/api/mandi' && req.method === 'GET'){ if(!lim(req, 'mandi', 'mandi')) return sendJSON(res, 429, {error: 'rate_limited'}); return handleMandi(req, res).catch(function(e){ console.warn('[ankurit] mandi:', e.message); sendJSON(res, 502, {error: 'unavailable', code: 'unavailable'}); }); }
  if(url === '/api/weather' && req.method === 'GET'){ if(!lim(req, 'wx', 'weather')) return sendJSON(res, 429, {error: 'rate_limited'}); return handleWeather(req, res).catch(function(e){ sendJSON(res, 502, {error: 'weather_unavailable'}); }); }
  if(url === '/api/revgeo' && req.method === 'GET'){ if(!lim(req, 'geo', 'geo')) return sendJSON(res, 429, {error: 'rate_limited'}); return handleRevGeo(req, res); }
  if(url === '/api/geosearch' && req.method === 'GET'){ if(!lim(req, 'geo', 'geo')) return sendJSON(res, 429, {error: 'rate_limited'}); return handleGeoSearch(req, res); }
  if(url === '/api/article' && req.method === 'GET'){ if(!lim(req, 'art', 'article')) return sendJSON(res, 429, {text: ''}); return handleArticle(req, res); }
  if(url === '/api/cropimgs' && req.method === 'GET' && /[?&]lib=1/.test(req.url)) return sendJSON(res, 200, photoLibrary(), 'public, max-age=300, s-maxage=3600');
  if(url === '/api/cropimgs' && req.method === 'GET') return getCropImgs().then(function(c){ sendJSON(res, 200, Object.assign({}, c.map, chosenPhotos(), ownPhotos()), Object.keys(c.map).length ? 'public, max-age=0, must-revalidate, s-maxage=300, stale-while-revalidate=86400' : 'no-store'); });
  if(url === '/api/photocands' && req.method === 'GET'){ const id = String(new URL(req.url, 'http://x').searchParams.get('id') || '').replace(/[^a-z]/g, ''); if(!CROP_WIKI[id]) return sendJSON(res, 400, {error: 'unknown crop'}); return photoCandidates(id).then(function(l){ sendJSON(res, 200, {id: id, photos: l}, ON_VERCEL ? 'public, s-maxage=86400' : 'no-store'); }).catch(function(e){ sendJSON(res, 502, {error: e.message}); }); }
  if(url === '/api/ai-check' && req.method === 'GET') return handleAICheck(req, res);
  if(url === '/api/news' && req.method === 'GET') return handleNews(req, res).catch(function(e){ console.warn('[ankurit] news:', e.message); sendJSON(res, 200, {updated: 0, items: [], sources: [], error: 'news_unavailable'}); });
  if(url.indexOf('/api/') === 0) return sendJSON(res, 404, {error: 'not_found'});
  if(req.method === 'GET' || req.method === 'HEAD') return serveStatic(req, res);
  res.writeHead(405, SEC_HEADERS); res.end();
}
module.exports = handler;
/* used by tools/get-crop-photos.js (same photo picker as the app) */
module.exports.inputTools = {AGRI: AGRI, PRICES: PRICES, cleanInfo: cleanInfo, enrichInfo: enrichInfo};
module.exports.photoTools = {CROP_WIKI: CROP_WIKI, firstPhoto: firstPhoto, rankedPhotos: rankedPhotos, photoQuery: photoQuery, ownPhotos: ownPhotos, PUBLIC_DIR: PUBLIC_DIR};

/* Running on your own computer / server:  node server.js */
if(require.main === module) http.createServer(handler).listen(PORT, function(){
  console.log('\n  Ankurit is running →  http://localhost:' + PORT);
  console.log('  AI: ' + (ANY_AI ? [GEMINI_KEYS.length ? 'Gemini (' + GEMINI_KEYS.length + ' key' + (GEMINI_KEYS.length > 1 ? 's' : '') + ')' : ''].concat(BACKUPS.map(function(b){ return b.name; })).filter(Boolean).join(' → ') : 'NOT CONFIGURED — add GEMINI_API_KEY to .env') + (WEB_SEARCH && GEMINI_KEY ? ' · web search ON for chat' : ''));
  console.log('  News: ' + FEEDS.length + ' sources (Agrowon first), refresh every ' + (NEWS_TTL / 60000) + ' min\n');
  getNews(false);   /* warm the news cache */
  getCropImgs();
  if(GEMINI_KEYS.length) listGeminiModels().then(function(l){ console.log('  Gemini models (in order): ' + l.join(', ') + '\n  Test AI: http://localhost:' + PORT + '/api/ai-check\n'); });
});
