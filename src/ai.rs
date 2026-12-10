//! AI proxy. Gemini first (several free models and keys, rotated when one is busy, out of quota or wrong),
//! then OpenAI-compatible backups (Groq, Mistral, OpenRouter, custom). Answers stream to the phone as they are written.

use crate::aiconf::{self, AICONF};
use crate::app;
use crate::config::Backup;
use crate::util::{self, js_len, js_slice, now_ms, truthy, TtlCache};
use axum::body::Body;
use axum::http::{HeaderMap, HeaderValue, Response};
use bytes::Bytes;
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet, VecDeque};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::mpsc::UnboundedSender;

const IDLE_MS: u64 = 30000;
const AI_CACHE_MS: u64 = 6 * 3_600_000;

/* ---------- errors ---------- */
#[derive(Clone, Debug, Default)]
pub struct AiErr {
    pub code: String,
    pub status: u16,
    pub msg: String,
    pub raw: String,
    pub bad_model: bool,
    pub no_thinking: bool,
    pub bad_schema: bool,
    pub timeout: bool,
    pub search_refused: bool,
}
impl AiErr {
    pub fn plain(msg: impl Into<String>) -> AiErr {
        AiErr { msg: msg.into(), ..Default::default() }
    }
    pub fn coded(code: &str, msg: impl Into<String>) -> AiErr {
        AiErr { code: code.into(), msg: msg.into(), ..Default::default() }
    }
}
impl std::fmt::Display for AiErr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.msg)
    }
}

static RE_QUOTA: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"(?i)RESOURCE_EXHAUSTED|quota"));
static RE_BADKEY: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"(?i)API key|API_KEY|api_key|PERMISSION_DENIED"));
static RE_MODEL: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"(?i)model"));
static RE_KEY_OR_THINK: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"(?i)API key|thinking"));
static RE_THINK: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"(?i)thinking"));
static RE_SCHEMA: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"(?i)schema"));
static RE_GONE_MODEL: LazyLock<regex::Regex> = LazyLock::new(|| {
    util::re(
        r"(?i)decommission|deprecat|no longer (supported|available)|not (found|exist|available|supported)|does not exist|unknown model|invalid model|model_not_found",
    )
});
static RE_APIKEY: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"(?i)API key"));
static RE_PERDAY: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"(?i)per ?day|PerDay|daily"));
static RE_IMG_MIME: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"(?i)^image/(jpeg|png|webp|heic|heif)$"));

pub fn upstream_error(provider: &str, status: u16, text: &str, model: &str) -> AiErr {
    let provider = if model.is_empty() { provider.to_string() } else { format!("{} ({})", provider, model) };
    let (code, msg) = if status == 429 || RE_QUOTA.is_match(text) {
        ("rate_limited", format!("{}: free limit reached.", provider))
    } else if (status == 400 || status == 403) && RE_BADKEY.is_match(text) {
        ("not_granted", format!("The {} API key is not valid.", provider))
    } else if status == 401 || status == 403 {
        ("not_granted", format!("The {} API key was rejected.", provider))
    } else if status == 404 {
        ("upstream_error", format!("{}: model not found.", provider))
    } else if status == 503 || status == 500 {
        ("busy", format!("{} is busy right now.", provider))
    } else {
        ("upstream_error", format!("{} error {}", provider, status))
    };
    eprintln!("[ankurit] {} {}", msg, util::squeeze(text, 160));
    AiErr { code: code.into(), status, msg, raw: js_slice(text, 600), ..Default::default() }
}
fn net_err(e: &reqwest::Error) -> AiErr {
    AiErr::plain(crate::net::err_short(e))
}

/* ---------- request body ---------- */
#[derive(Clone, Debug)]
pub struct Msg {
    pub role: String,
    pub content: String,
}
#[derive(Clone, Debug)]
pub struct Img {
    pub mime: String,
    pub data: String,
}
#[derive(Clone, Debug, Default)]
/// `schema`: optional JSON Schema the answer must follow (Gemini structured output; other services get plain JSON mode).
pub struct AiBody {
    pub system: String,
    pub messages: Vec<Msg>,
    pub images: Vec<Img>,
    pub task: String,
    pub json: bool,
    pub schema: Option<Value>,
}
impl AiBody {
    pub fn simple(system: &str, prompt: &str, task: &str) -> AiBody {
        AiBody { system: system.into(), messages: vec![Msg { role: "user".into(), content: prompt.into() }], task: task.into(), ..Default::default() }
    }
}

/// Merge consecutive turns with the same role (Gemini expects alternating roles); the first and the last turn must be the
/// user's (newer models refuse a request that ends with a model turn).
pub fn normalise(messages: &[Msg]) -> Vec<Msg> {
    let mut out: Vec<Msg> = Vec::new();
    for m in messages {
        let role = if m.role == "assistant" { "assistant" } else { "user" };
        let content = js_slice(&m.content, 60000);
        if content.is_empty() {
            continue;
        }
        match out.last_mut() {
            Some(l) if l.role == role => {
                l.content.push_str("\n\n");
                l.content.push_str(&content);
            }
            _ => out.push(Msg { role: role.into(), content }),
        }
    }
    while out.first().map(|m| m.role != "user").unwrap_or(false) {
        out.remove(0);
    }
    while out.last().map(|m| m.role != "user").unwrap_or(false) {
        out.pop();
    }
    out
}

fn valid_task(t: &str) -> bool {
    matches!(t, "chat" | "guide" | "json" | "vision" | "short")
}
pub fn task_of(b: &AiBody) -> &str {
    if valid_task(&b.task) {
        &b.task
    } else if !b.images.is_empty() {
        "vision"
    } else if b.json {
        "json"
    } else {
        "chat"
    }
}

/* ---------- shared AI state (kept while the server / function instance lives) ---------- */
pub struct AiGlobals {
    pub web_search: AtomicBool,
    models: Mutex<Option<Vec<String>>>,
    current: Mutex<String>,
    resting: Mutex<HashMap<String, u64>>,
    bad_models: Mutex<HashSet<String>>,
    bad_keys: Mutex<HashSet<String>>,
    key_rest: Mutex<HashMap<String, u64>>,
    bad_backups: Mutex<HashMap<String, u64>>,
    cache: TtlCache<String>,
}
impl AiGlobals {
    pub fn new(cfg: &crate::config::Config) -> AiGlobals {
        AiGlobals {
            web_search: AtomicBool::new(cfg.web_search),
            models: Mutex::new(None),
            current: Mutex::new(if cfg.env_model.is_empty() {
                AICONF.fallback_models.first().cloned().unwrap_or_default()
            } else {
                cfg.env_model.clone()
            }),
            resting: Mutex::new(HashMap::new()),
            bad_models: Mutex::new(HashSet::new()),
            bad_keys: Mutex::new(HashSet::new()),
            key_rest: Mutex::new(HashMap::new()),
            bad_backups: Mutex::new(HashMap::new()),
            cache: TtlCache::new(300),
        }
    }
    pub fn is_bad_model(&self, m: &str) -> bool {
        self.bad_models.lock().unwrap().contains(m)
    }
    pub fn bad_key(&self, k: &str) -> bool {
        self.bad_keys.lock().unwrap().contains(k)
    }
    fn backup_model_bad(&self, b: &Backup, model: &str) -> bool {
        self.bad_backups.lock().unwrap().get(&format!("{}|{}", b.name, model)).map(|t| *t > now_ms()).unwrap_or(false)
    }
    /// The model a backup should use now: its configured model or, once that one was refused as retired / unknown, the
    /// current default from lib/ai-config.json (only on the same service). None = skip this backup for a while.
    pub fn backup_model(&self, b: &Backup, images: bool) -> Option<String> {
        let configured = if images { &b.vision } else { &b.model };
        if configured.is_empty() {
            return None;
        }
        if !self.backup_model_bad(b, configured) {
            return Some(configured.clone());
        }
        let d = AICONF.backup(&b.service);
        let fallback = if images { d.vision_model } else { d.model };
        let same_service = b.base.trim_end_matches('/') == d.base.trim_end_matches('/');
        (same_service && !fallback.is_empty() && &fallback != configured && !self.backup_model_bad(b, &fallback)).then_some(fallback)
    }
    /// A backup with no usable model right now (its models were refused recently).
    pub fn backup_resting(&self, b: &Backup, images: bool) -> bool {
        self.backup_model(b, images).is_none()
    }
}

/// One answer being produced: what was already sent, whether the phone went away, which model answered.
pub struct Run {
    sent: AtomicUsize,
    closed: AtomicBool,
    tx: Option<UnboundedSender<Bytes>>,
    t0: Mutex<Option<Instant>>,
    no_thinking: AtomicBool,
    no_schema: AtomicBool,
    pub model: Mutex<String>,
}
impl Run {
    pub fn new(tx: Option<UnboundedSender<Bytes>>) -> Run {
        Run {
            sent: AtomicUsize::new(0),
            closed: AtomicBool::new(false),
            tx,
            t0: Mutex::new(None),
            no_thinking: AtomicBool::new(false),
            no_schema: AtomicBool::new(false),
            model: Mutex::new(String::new()),
        }
    }
    pub fn sent(&self) -> usize {
        self.sent.load(Ordering::Relaxed)
    }
    pub fn is_closed(&self) -> bool {
        self.closed.load(Ordering::Relaxed) || self.tx.as_ref().map(|t| t.is_closed()).unwrap_or(false)
    }
    fn write(&self, chunk: String) {
        if let Some(tx) = &self.tx {
            if tx.send(Bytes::from(chunk)).is_err() {
                self.closed.store(true, Ordering::Relaxed);
            }
        }
    }
}

fn key_tag(k: &str) -> String {
    format!("key #{}", app().cfg.gemini_keys.iter().position(|x| x == k).map(|i| i as i64 + 1).unwrap_or(0))
}

pub async fn list_gemini_models() -> Vec<String> {
    let a = app();
    if let Some(l) = a.ai.models.lock().unwrap().clone() {
        return l;
    }
    let mut names: Vec<String> = Vec::new();
    let key = a.cfg.gemini_keys.first().cloned().unwrap_or_default();
    let r = a
        .net
        .client
        .get(format!("{}/v1beta/models?pageSize=1000", a.cfg.gemini_base))
        .header("x-goog-api-key", key)
        .timeout(Duration::from_secs(10))
        .send()
        .await;
    match r {
        Ok(r) => match r.json::<Value>().await {
            Ok(j) => {
                if let Some(ms) = j.get("models").and_then(|m| m.as_array()) {
                    for m in ms {
                        let ok = m
                            .get("supportedGenerationMethods")
                            .and_then(|x| x.as_array())
                            .map(|l| l.iter().any(|x| x == "generateContent"))
                            .unwrap_or(false);
                        if ok {
                            let n = util::gs(m, "name");
                            names.push(n.strip_prefix("models/").unwrap_or(&n).to_string());
                        }
                    }
                }
            }
            Err(e) => eprintln!("[ankurit] Could not list Gemini models: {}", crate::net::err_short(&e)),
        },
        Err(e) => eprintln!("[ankurit] Could not list Gemini models: {}", crate::net::err_short(&e)),
    }
    let mut list = if names.is_empty() { AICONF.fallback_models.clone() } else { aiconf::order_models(&names) };
    if !a.cfg.env_models.is_empty() {
        list = a.cfg.env_models.clone();
    }
    let env_model = &a.cfg.env_model;
    if !env_model.is_empty() {
        let mut l = vec![env_model.clone()];
        l.extend(list.into_iter().filter(|n| n != env_model));
        list = l;
    }
    if list.is_empty() {
        list = AICONF.fallback_models.clone();
    }
    if !names.is_empty() {
        *a.ai.models.lock().unwrap() = Some(list.clone());
    }
    list
}

/// generationConfig for one model and task. Gemini 3 and newer: a thinking level and no sampling settings (they are
/// ignored there, and future models refuse them). Gemini 2.x: temperature, top_p and a thinking budget (not for Lite).
pub fn generation_config(model: &str, task: &str, json: bool, schema: Option<&Value>, no_thinking: bool) -> Map<String, Value> {
    let t = AICONF.task(task);
    let lite = model.contains("lite");
    let mut cfg = Map::new();
    cfg.insert("maxOutputTokens".into(), json!(t.max_output_tokens));
    if aiconf::is_legacy(model) {
        cfg.insert("temperature".into(), json!(t.temperature));
        cfg.insert("topP".into(), json!(t.top_p));
        if !no_thinking && !lite {
            cfg.insert("thinkingConfig".into(), json!({"thinkingBudget": t.thinking_budget}));
        }
    } else if !no_thinking {
        let level = if lite { aiconf::cap_level(&t.thinking_level, &AICONF.lite_max_thinking) } else { t.thinking_level.as_str() };
        cfg.insert("thinkingConfig".into(), json!({"thinkingLevel": level}));
    }
    if json {
        cfg.insert("responseMimeType".into(), json!("application/json"));
        if let Some(sc) = schema {
            cfg.insert("responseJsonSchema".into(), sc.clone());
        }
    }
    cfg
}

/// How long to wait for the first words of an answer: the task's time from lib/ai-config.json (+15 s to upload photos),
/// never less than AI_TIMEOUT_SEC (which can only make waits longer, e.g. for very slow connections).
fn first_byte_ms(task: &str, images: bool) -> u64 {
    let photos = if images { 15000 } else { 0 };
    let per_task = AICONF.task(task).first_byte_sec * 1000 + if task == "vision" { 0 } else { photos };
    per_task.max(app().cfg.ai_timeout_ms + photos)
}

/* ---------- reading a server-sent-events stream ---------- */
pub struct SseReader {
    resp: reqwest::Response,
    buf: Vec<u8>,
    queue: VecDeque<String>,
    done: bool,
}
impl SseReader {
    pub fn new(resp: reqwest::Response) -> SseReader {
        SseReader { resp, buf: Vec::new(), queue: VecDeque::new(), done: false }
    }
    pub async fn next_event(&mut self) -> Result<Option<String>, AiErr> {
        loop {
            if let Some(d) = self.queue.pop_front() {
                return Ok(Some(d));
            }
            if self.done {
                return Ok(None);
            }
            match self.resp.chunk().await {
                Ok(Some(c)) => {
                    self.buf.extend_from_slice(&c);
                    self.split();
                }
                Ok(None) => self.done = true,
                Err(e) => return Err(net_err(&e)),
            }
        }
    }
    fn split(&mut self) {
        if self.buf.contains(&b'\r') {
            let n = self.buf.len();
            let mut out = Vec::with_capacity(n);
            for i in 0..n {
                if self.buf[i] == b'\r' && i + 1 < n && self.buf[i + 1] == b'\n' {
                    continue;
                }
                out.push(self.buf[i]);
            }
            self.buf = out;
        }
        while let Some(i) = self.buf.windows(2).position(|w| w == b"\n\n") {
            let ev: Vec<u8> = self.buf.drain(..i + 2).collect();
            let ev = String::from_utf8_lossy(&ev[..i]);
            let data: Vec<&str> = ev.split('\n').filter(|l| l.starts_with("data:")).map(|l| l[5..].trim()).collect();
            let data = data.join("");
            if !data.is_empty() {
                self.queue.push_back(data);
            }
        }
    }
}

type OnDelta<'a> = &'a mut (dyn FnMut(&str) + Send);

async fn stream_gemini(
    model: &str,
    body: &AiBody,
    on_delta: OnDelta<'_>,
    use_tools: bool,
    no_thinking: bool,
    no_schema: bool,
    key: &str,
) -> Result<(), AiErr> {
    let a = app();
    let msgs = normalise(&body.messages);
    let mut contents: Vec<Value> =
        msgs.iter().map(|m| json!({"role": if m.role == "assistant" { "model" } else { "user" }, "parts": [{"text": m.content}]})).collect();
    if !body.images.is_empty() {
        if let Some(last) = contents.last_mut() {
            if let Some(parts) = last.get_mut("parts").and_then(|p| p.as_array_mut()) {
                for im in body.images.iter().take(3) {
                    parts.push(
                        json!({"inline_data": {"mime_type": if im.mime.is_empty() { "image/jpeg" } else { im.mime.as_str() }, "data": im.data}}),
                    );
                }
            }
        }
    }
    let task = task_of(body);
    let schema = if no_schema || use_tools { None } else { body.schema.as_ref() };
    let cfg = generation_config(model, task, body.json, schema, no_thinking);
    let mut payload = json!({"contents": contents, "generationConfig": cfg});
    if !body.system.is_empty() {
        payload["systemInstruction"] = json!({"parts": [{"text": js_slice(&body.system, 20000)}]});
    }
    if use_tools {
        payload["tools"] = json!([{"google_search": {}}]);
    }

    let first = first_byte_ms(task, !body.images.is_empty());
    let tag = if a.cfg.gemini_keys.len() > 1 { format!(", {}", key_tag(key)) } else { String::new() };
    let too_slow = || {
        let e = AiErr { code: "busy".into(), status: 504, timeout: true, msg: format!("gemini model {} was too slow", model), ..Default::default() };
        eprintln!("[ankurit] {}", e.msg);
        e
    };
    let mut deadline = tokio::time::Instant::now() + Duration::from_millis(first);
    let req = a
        .net
        .client
        .post(format!("{}/v1beta/models/{}:streamGenerateContent?alt=sse", a.cfg.gemini_base, model))
        .header("content-type", "application/json")
        .header("accept-encoding", "identity")
        .header("x-goog-api-key", key)
        .body(payload.to_string());
    let resp = match tokio::time::timeout_at(deadline, req.send()).await {
        Err(_) => return Err(too_slow()),
        Ok(Err(e)) => return Err(net_err(&e)),
        Ok(Ok(r)) => r,
    };
    let status = resp.status().as_u16();
    if !resp.status().is_success() {
        let txt = match tokio::time::timeout_at(deadline, resp.text()).await {
            Err(_) => return Err(too_slow()),
            Ok(r) => r.unwrap_or_default(),
        };
        let mut err = upstream_error("gemini", status, &txt, &format!("{}{}", model, tag));
        if status == 404 || (status == 400 && RE_MODEL.is_match(&txt) && !RE_KEY_OR_THINK.is_match(&txt)) {
            err.bad_model = true;
        }
        if status == 400 && RE_THINK.is_match(&txt) {
            err.no_thinking = true;
        }
        if status == 400 && schema.is_some() && RE_SCHEMA.is_match(&txt) {
            err.bad_schema = true;
            err.bad_model = false;
        }
        return Err(err);
    }
    let mut sse = SseReader::new(resp);
    loop {
        match tokio::time::timeout_at(deadline, sse.next_event()).await {
            Err(_) => return Err(too_slow()),
            Ok(Err(e)) => return Err(e),
            Ok(Ok(None)) => return Ok(()),
            Ok(Ok(Some(data))) => {
                let j: Value = serde_json::from_str(&data).map_err(|_| AiErr::plain(format!("gemini ({}) sent an unreadable answer", model)))?;
                if let Some(er) = j.get("error") {
                    let code = er.get("code").and_then(|c| c.as_u64()).filter(|c| *c > 0 && *c < 1000).unwrap_or(500) as u16;
                    return Err(upstream_error("gemini", code, &er.to_string(), model));
                }
                if let Some(parts) = j.pointer("/candidates/0/content/parts").and_then(|p| p.as_array()) {
                    for p in parts {
                        if let Some(t) = p.get("text").and_then(|t| t.as_str()) {
                            if !t.is_empty() && !truthy(p.get("thought")) {
                                on_delta(t);
                            }
                        }
                    }
                }
                deadline = tokio::time::Instant::now() + Duration::from_millis(IDLE_MS);
            }
        }
    }
}

async fn gemini_provider(body: &AiBody, on_delta: OnDelta<'_>, run: &Run) -> Result<(), AiErr> {
    let a = app();
    let g = &a.ai;
    'restart: loop {
        let task = task_of(body);
        let tools = g.web_search.load(Ordering::Relaxed) && task == "chat" && !body.json;
        let all: Vec<String> = list_gemini_models().await.into_iter().filter(|m| !g.is_bad_model(m)).collect();
        let now = now_ms();
        let resting = g.resting.lock().unwrap().clone();
        let rests = |m: &String| resting.get(m).map(|t| *t > now).unwrap_or(false);
        let mut order: Vec<String> = all.iter().filter(|m| !rests(m)).chain(all.iter().filter(|m| rests(m))).cloned().collect();
        if task == "short" {
            let (lite, other): (Vec<String>, Vec<String>) = order.into_iter().partition(|m| m.contains("lite"));
            order = lite.into_iter().chain(other).collect();
        }
        let mut last_err: Option<AiErr> = None;
        let t0 = *run.t0.lock().unwrap().get_or_insert_with(Instant::now);
        for model in &order {
            let keys: Vec<String> = a.cfg.gemini_keys.iter().filter(|k| !g.bad_key(k)).cloned().collect();
            let fresh: Vec<String> = {
                let kr = g.key_rest.lock().unwrap();
                keys.iter().filter(|k| !(kr.get(&format!("{}|{}", k, model)).map(|t| *t > now_ms()).unwrap_or(false))).cloned().collect()
            };
            for key in if fresh.is_empty() { keys } else { fresh } {
                if run.is_closed() {
                    return Ok(());
                }
                if t0.elapsed() > Duration::from_secs(AICONF.give_up_sec) {
                    return Err(last_err.unwrap_or_else(|| AiErr::plain("AI took too long")));
                }
                match stream_gemini(
                    model,
                    body,
                    on_delta,
                    tools,
                    run.no_thinking.load(Ordering::Relaxed),
                    run.no_schema.load(Ordering::Relaxed),
                    &key,
                )
                .await
                {
                    Ok(()) => {
                        {
                            let mut cur = g.current.lock().unwrap();
                            if *cur != *model {
                                *cur = model.clone();
                                eprintln!("[ankurit] Answered by Gemini model: {}", model);
                            }
                        }
                        *run.model.lock().unwrap() =
                            format!("{}{}", model, if a.cfg.gemini_keys.len() > 1 { format!(" ({})", key_tag(&key)) } else { String::new() });
                        return Ok(());
                    }
                    Err(mut e) => {
                        last_err = Some(e.clone());
                        if run.sent() > 0 {
                            return Err(e);
                        } /* never mix two half answers */
                        if e.no_thinking && !run.no_thinking.load(Ordering::Relaxed) {
                            run.no_thinking.store(true, Ordering::Relaxed);
                            match stream_gemini(model, body, on_delta, tools, true, run.no_schema.load(Ordering::Relaxed), &key).await {
                                Ok(()) => {
                                    *run.model.lock().unwrap() = model.clone();
                                    return Ok(());
                                }
                                Err(e2) => {
                                    e = e2;
                                    last_err = Some(e.clone());
                                }
                            }
                        }
                        /* a schema this model cannot follow: ask again with plain JSON mode */
                        if e.bad_schema && !run.no_schema.load(Ordering::Relaxed) && run.sent() == 0 {
                            run.no_schema.store(true, Ordering::Relaxed);
                            eprintln!("[ankurit] {} refused the answer schema — using plain JSON.", model);
                            match stream_gemini(model, body, on_delta, tools, run.no_thinking.load(Ordering::Relaxed), true, &key).await {
                                Ok(()) => {
                                    *run.model.lock().unwrap() = model.clone();
                                    return Ok(());
                                }
                                Err(e2) => {
                                    e = e2;
                                    last_err = Some(e.clone());
                                }
                            }
                        }
                        if tools && e.status == 400 && !e.bad_model && !RE_APIKEY.is_match(&e.raw) {
                            eprintln!("[ankurit] Web search not available for this model/key — turning it off.");
                            g.web_search.store(false, Ordering::Relaxed);
                            continue 'restart;
                        }
                        if e.code == "not_granted" {
                            g.bad_keys.lock().unwrap().insert(key.clone());
                            eprintln!("[ankurit] Gemini {} is not valid — skipping it.", key_tag(&key));
                            continue;
                        }
                        if e.code == "rate_limited" {
                            g.key_rest
                                .lock()
                                .unwrap()
                                .insert(format!("{}|{}", key, model), now_ms() + if RE_PERDAY.is_match(&e.raw) { 3 * 3_600_000 } else { 60000 });
                            continue;
                        }
                        if e.bad_model {
                            g.bad_models.lock().unwrap().insert(model.clone());
                            break;
                        }
                        if e.code == "busy" {
                            g.resting.lock().unwrap().insert(model.clone(), now_ms() + 120000);
                            break;
                        }
                        return Err(e);
                    }
                }
            }
        }
        if !a.cfg.gemini_keys.iter().any(|k| !g.bad_key(k)) {
            return Err(AiErr::coded("not_granted", "All Gemini API keys are invalid"));
        }
        return Err(last_err.unwrap_or_else(|| AiErr::plain("No Gemini model available")));
    }
}

/// OpenAI-compatible chat completions (Groq, Mistral, OpenRouter, OpenAI…), streamed.
/// One backup service: its model, or the current default model when the saved one turns out to be retired.
async fn openai_provider(body: &AiBody, on_delta: OnDelta<'_>, run: Option<&Run>, bk: &Backup) -> Result<(), AiErr> {
    let has_img = !body.images.is_empty();
    let mut last: Option<AiErr> = None;
    for _ in 0..2 {
        let Some(model) = app().ai.backup_model(bk, has_img) else { break };
        match openai_once(body, &mut *on_delta, run, bk, &model).await {
            Err(e) if e.bad_model => last = Some(e), /* marked as retired inside: the next round takes the default model */
            r => return r,
        }
    }
    Err(last.unwrap_or_else(|| AiErr::coded("busy", format!("{} has no usable model right now", bk.name))))
}

async fn openai_once(body: &AiBody, on_delta: OnDelta<'_>, run: Option<&Run>, bk: &Backup, model: &str) -> Result<(), AiErr> {
    let a = app();
    let has_img = !body.images.is_empty();
    let mut msgs: Vec<Value> = normalise(&body.messages).into_iter().map(|m| json!({"role": m.role, "content": m.content})).collect();
    if has_img {
        if let Some(last) = msgs.last_mut() {
            let mut c = vec![json!({"type": "text", "text": last["content"].clone()})];
            for im in body.images.iter().take(3) {
                c.push(json!({"type": "image_url", "image_url": {"url": format!("data:{};base64,{}", if im.mime.is_empty() { "image/jpeg" } else { im.mime.as_str() }, im.data)}}));
            }
            last["content"] = Value::Array(c);
        }
    }
    if !body.system.is_empty() {
        msgs.insert(0, json!({"role": "system", "content": js_slice(&body.system, 20000)}));
    }
    let task = task_of(body);
    let t = AICONF.task(task);
    let mut payload = json!({"model": model, "messages": msgs, "max_tokens": t.max_output_tokens.min(AICONF.backup_max_tokens), "stream": true});
    /* reasoning models (gpt-oss, o-series …) choose their own sampling */
    if !AICONF.no_sampling.is_match(model) {
        payload["temperature"] = json!(t.temperature);
        payload["top_p"] = json!(t.top_p);
    }
    if body.json {
        payload["response_format"] = json!({"type": "json_object"});
    }
    let too_slow = || AiErr::coded("busy", format!("{} was too slow", bk.name));
    let mut deadline = tokio::time::Instant::now() + Duration::from_millis(first_byte_ms(task, has_img));
    let req = a
        .net
        .client
        .post(format!("{}/chat/completions", bk.base))
        .header("content-type", "application/json")
        .header("accept-encoding", "identity")
        .header("authorization", format!("Bearer {}", bk.key))
        .header("http-referer", "https://ankurit.app")
        .header("x-title", "Ankurit")
        .body(payload.to_string());
    let resp = match tokio::time::timeout_at(deadline, req.send()).await {
        Err(_) => return Err(too_slow()),
        Ok(Err(e)) => return Err(net_err(&e)),
        Ok(Ok(r)) => r,
    };
    let status = resp.status().as_u16();
    if !resp.status().is_success() {
        let txt = match tokio::time::timeout_at(deadline, resp.text()).await {
            Err(_) => return Err(too_slow()),
            Ok(r) => r.unwrap_or_default(),
        };
        let mut e = upstream_error(&bk.name, status, &txt, model);
        /* a retired or unknown model: skip this backup for a while instead of trying it on every question */
        if status == 404 || (status == 400 && RE_GONE_MODEL.is_match(&txt) && !RE_BADKEY.is_match(&txt)) {
            e.bad_model = true;
            a.ai.bad_backups.lock().unwrap().insert(format!("{}|{}", bk.name, model), now_ms() + AICONF.bad_model_minutes * 60000);
            eprintln!(
                "[ankurit] {} model \"{}\" is not available (retired or unknown) — update it in your settings; defaults are in lib/ai-config.json.",
                bk.name, model
            );
        }
        return Err(e);
    }
    let mut sse = SseReader::new(resp);
    loop {
        match tokio::time::timeout_at(deadline, sse.next_event()).await {
            Err(_) => return Err(too_slow()),
            Ok(Err(e)) => return Err(e),
            Ok(Ok(None)) => break,
            Ok(Ok(Some(data))) => {
                if data == "[DONE]" {
                    continue;
                }
                let j: Value = serde_json::from_str(&data).map_err(|_| AiErr::plain(format!("{} sent an unreadable answer", bk.name)))?;
                if let Some(er) = j.get("error") {
                    let code = er.get("code").and_then(|c| c.as_u64()).filter(|c| *c > 0 && *c < 1000).unwrap_or(500) as u16;
                    return Err(upstream_error(&bk.name, code, &er.to_string(), model));
                }
                match j.pointer("/choices/0/delta/content") {
                    Some(Value::String(s)) if !s.is_empty() => on_delta(s),
                    Some(Value::Array(l)) => {
                        let s: String = l.iter().map(|x| util::gs(x, "text")).collect();
                        if !s.is_empty() {
                            on_delta(&s);
                        }
                    }
                    _ => {}
                }
                deadline = tokio::time::Instant::now() + Duration::from_millis(IDLE_MS);
            }
        }
    }
    if let Some(r) = run {
        *r.model.lock().unwrap() = format!("{} ({})", bk.name, model);
    }
    Ok(())
}

/* ---------- /api/ai ---------- */
fn cache_key(b: &AiBody) -> Option<String> {
    let t = task_of(b);
    if t == "chat" && b.messages.len() > 1 {
        return None;
    } /* follow-up chat depends on the conversation */
    let msgs: Vec<Value> = b.messages.iter().map(|m| json!([m.role, m.content])).collect();
    Some(util::hash_key(&json!([t, b.system, msgs, b.json, b.schema]).to_string()))
}

pub fn parse_body(v: &Value) -> Result<AiBody, &'static str> {
    let o = v.as_object().ok_or("invalid_request")?;
    let msgs = o.get("messages").and_then(|m| m.as_array()).filter(|m| !m.is_empty()).ok_or("invalid_request")?;
    if msgs.len() > 40 {
        return Err("invalid_request");
    }
    let mut messages = Vec::new();
    for m in msgs {
        let role = m.get("role").and_then(|r| r.as_str()).unwrap_or("");
        let content = m.get("content").and_then(|c| c.as_str());
        match content {
            Some(c) if (role == "user" || role == "assistant") && js_len(c) <= 24000 => messages.push(Msg { role: role.into(), content: c.into() }),
            _ => return Err("invalid_request"),
        }
    }
    let system = match o.get("system") {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) if js_len(s) <= 24000 => s.clone(),
        _ => return Err("invalid_request"),
    };
    let mut images = Vec::new();
    match o.get("images") {
        None | Some(Value::Null) => {}
        Some(Value::Array(l)) if l.len() <= 3 => {
            for im in l {
                let data = im.get("data").and_then(|d| d.as_str());
                let mime = im.get("mime").map(util::s).unwrap_or_default();
                match data {
                    Some(d) if js_len(d) <= 9 * 1024 * 1024 && RE_IMG_MIME.is_match(&mime) => images.push(Img { mime, data: d.into() }),
                    _ => return Err("image_rejected"),
                }
            }
        }
        _ => return Err("image_rejected"),
    }
    let task = match o.get("task") {
        Some(Value::String(t)) => t.clone(),
        _ => String::new(),
    };
    let schema = match o.get("schema") {
        None | Some(Value::Null) => None,
        Some(v @ Value::Object(_)) if v.to_string().len() <= 20000 => Some(v.clone()),
        _ => return Err("invalid_request"),
    };
    Ok(AiBody { system, messages, images, task, json: truthy(o.get("json")) || schema.is_some(), schema })
}

pub async fn handle_ai(h: &HeaderMap, remote: Option<SocketAddr>, raw: Result<Bytes, ()>) -> Response<Body> {
    let a = app();
    if !util::origin_ok(h, &a.cfg.allowed_origins) {
        return util::json(403, &json!({"code": "forbidden"}), None);
    }
    if !a.rl.limit_ok(h, remote, "ai", a.cfg.rate_per_min, a.cfg.rate_per_min * 25) {
        return util::json(429, &json!({"code": "rate_limited"}), None);
    }
    if !a.cfg.any_ai() {
        return util::json(503, &json!({"code": "not_granted"}), None);
    }
    let Ok(raw) = raw else { return util::json(413, &json!({"code": "too_large"}), None) };
    let Ok(v) = serde_json::from_slice::<Value>(&raw) else { return util::json(400, &json!({"code": "invalid_request"}), None) };
    let body = match parse_body(&v) {
        Ok(b) => b,
        Err(code) => return util::json(400, &json!({"code": code}), None),
    };

    let (tx, rx) = tokio::sync::mpsc::unbounded_channel::<Bytes>();
    tokio::spawn(run_ai(body, tx));
    let stream = futures_util::StreamExt::map(tokio_stream::wrappers::UnboundedReceiverStream::new(rx), Ok::<Bytes, std::convert::Infallible>);
    let mut r = Response::new(Body::from_stream(stream));
    let hh = r.headers_mut();
    hh.insert("content-type", HeaderValue::from_static("text/event-stream; charset=utf-8"));
    hh.insert("cache-control", HeaderValue::from_static("no-store"));
    hh.insert("x-accel-buffering", HeaderValue::from_static("no"));
    r
}

fn delta_event(t: &str) -> String {
    format!("data: {}\n\n", json!({"delta": t}))
}

async fn run_ai(body: AiBody, tx: UnboundedSender<Bytes>) {
    let a = app();
    let run = Run::new(Some(tx));
    let has_images = !body.images.is_empty();
    let ckey = if has_images { None } else { cache_key(&body) };
    if let Some(k) = &ckey {
        if let Some(hit) = a.ai.cache.get(k, AI_CACHE_MS) {
            run.sent.fetch_add(js_len(&hit), Ordering::Relaxed);
            run.write(delta_event(&hit));
            return;
        }
    }
    let task = task_of(&body).to_string();
    #[derive(Clone, Copy)]
    enum P {
        Gemini,
        Backup(usize),
    }
    let mut backups: VecDeque<P> = a
        .cfg
        .backups
        .iter()
        .enumerate()
        .filter(|(_, b)| (!has_images || !b.vision.is_empty()) && !a.ai.backup_resting(b, has_images))
        .map(|(i, _)| P::Backup(i))
        .collect();
    let fast_first =
        !has_images && a.cfg.backups.first().map(|b| b.name == "Groq").unwrap_or(false) && (task == "short" || (a.cfg.fast_chat && task == "chat"));
    let mut order: Vec<P> = Vec::new();
    if fast_first {
        if let Some(p) = backups.pop_front() {
            order.push(p);
        }
    }
    if !a.cfg.gemini_keys.is_empty() {
        order.push(P::Gemini);
    }
    order.extend(backups);

    let mut all = String::new();
    let mut last_err: Option<AiErr> = None;
    {
        let collect = ckey.is_some();
        let run_ref = &run;
        let all_ref = &mut all;
        let mut on_delta = move |t: &str| {
            if collect {
                all_ref.push_str(t);
            }
            if run_ref.is_closed() {
                return;
            }
            run_ref.sent.fetch_add(js_len(t), Ordering::Relaxed);
            run_ref.write(delta_event(t));
        };
        'outer: for p in &order {
            for attempt in 0..2 {
                let r = match p {
                    P::Gemini => gemini_provider(&body, &mut on_delta, &run).await,
                    P::Backup(i) => openai_provider(&body, &mut on_delta, Some(&run), &a.cfg.backups[*i]).await,
                };
                match r {
                    Ok(()) => {
                        last_err = None;
                        break 'outer;
                    }
                    Err(e) => {
                        let busy = e.code == "busy";
                        last_err = Some(e);
                        if run.sent() > 0 || run.is_closed() {
                            break 'outer;
                        }
                        if busy && attempt == 0 && order.len() == 1 {
                            tokio::time::sleep(Duration::from_millis(2500)).await;
                            continue;
                        }
                        break;
                    }
                }
            }
        }
    }
    if last_err.is_none() {
        if let Some(k) = &ckey {
            if js_len(&all) > 20 {
                a.ai.cache.set(k, all);
            }
        }
    }
    if let Some(e) = &last_err {
        eprintln!("[ankurit] AI failed: {} {}", e.code, e.msg);
        if !run.is_closed() {
            let code = if ["busy", "rate_limited", "not_granted", "image_rejected", "images_unavailable"].contains(&e.code.as_str()) {
                e.code.as_str()
            } else {
                "upstream_error"
            };
            run.write(format!("data: {}\n\n", json!({"error": {"code": code}})));
        }
    }
}

/* ---------- /api/status and /api/ai-check ---------- */
pub fn status() -> Value {
    let a = app();
    json!({
        "ai": a.cfg.any_ai(),
        "vision": !a.cfg.gemini_keys.is_empty() || a.cfg.backups.iter().any(|b| !b.vision.is_empty()),
        "provider": if !a.cfg.gemini_keys.is_empty() { "gemini".to_string() } else { a.cfg.backups.first().map(|b| b.name.clone()).unwrap_or_else(|| "none".into()) },
        "webSearch": a.ai.web_search.load(Ordering::Relaxed) && !a.cfg.gemini_keys.is_empty(),
    })
}

fn secs(t0: Instant) -> f64 {
    (t0.elapsed().as_millis() as f64 / 100.0).round() / 10.0
}

/// Owner-only: makes real AI calls and names your keys. Locally it is open; online it needs ?token=<ADMIN_TOKEN>.
pub async fn handle_ai_check(ip: String, remote: Option<SocketAddr>, token: String) -> Response<Body> {
    let a = app();
    let local = !a.cfg.on_vercel
        && remote
            .map(|r| match r.ip() {
                std::net::IpAddr::V4(v) => v.is_loopback() && v.octets() == [127, 0, 0, 1],
                std::net::IpAddr::V6(v) => v.is_loopback() || v.to_ipv4_mapped().map(|x| x.octets() == [127, 0, 0, 1]).unwrap_or(false),
            })
            .unwrap_or(false);
    if !local && !(!a.cfg.admin_token.is_empty() && token == a.cfg.admin_token) {
        return util::json(404, &json!({"error": "not_found"}), None);
    }
    if !a.rl.ok(&ip, "aicheck", 3) {
        return util::json(429, &json!({"error": "rate_limited"}), None);
    }
    if !a.cfg.any_ai() {
        return util::json(
            200,
            &json!({"ok": false, "problem": "No AI key in .env — add GEMINI_API_KEY (and optionally GROQ_API_KEY / MISTRAL_API_KEY)."}),
            None,
        );
    }
    let ping = AiBody::simple("", "Reply with the single word OK.", "short");
    let mut results: Vec<Value> = Vec::new();
    for key in &a.cfg.gemini_keys {
        let t0 = Instant::now();
        let mut model = String::new();
        let mut problem = String::new();
        let models: Vec<String> = list_gemini_models().await.into_iter().filter(|m| !a.ai.is_bad_model(m)).collect();
        for m in &models {
            let mut text = String::new();
            let mut cb = |t: &str| text.push_str(t);
            match stream_gemini(m, &ping, &mut cb, false, false, true, key).await {
                Ok(()) => {
                    model = m.clone();
                    problem.clear();
                    break;
                }
                Err(e) => {
                    problem = e.msg.clone();
                    if e.code == "not_granted" {
                        break;
                    }
                    if e.bad_model {
                        a.ai.bad_models.lock().unwrap().insert(m.clone());
                    }
                    if e.code == "busy" {
                        a.ai.resting.lock().unwrap().insert(m.clone(), now_ms() + 120000);
                    }
                }
            }
        }
        let tail: String = {
            let c: Vec<char> = key.chars().collect();
            c[c.len().saturating_sub(4)..].iter().collect()
        };
        let mut r = json!({"service": format!("Gemini {} (…{})", key_tag(key), tail), "ok": !model.is_empty(), "seconds": secs(t0)});
        if model.is_empty() {
            r["problem"] = json!(problem);
        } else {
            r["model"] = json!(model);
        }
        results.push(r);
    }
    for bk in &a.cfg.backups {
        let t0 = Instant::now();
        let mut text = String::new();
        let mut cb = |t: &str| text.push_str(t);
        match openai_provider(&ping, &mut cb, None, bk).await {
            Ok(()) => results.push(json!({"service": bk.name, "ok": true, "model": bk.model, "photo_model": if bk.vision.is_empty() { "none (text only)".to_string() } else { bk.vision.clone() }, "seconds": secs(t0)})),
            Err(e) => results.push(json!({"service": bk.name, "ok": false, "model": bk.model, "problem": e.msg})),
        }
    }
    let ok_count = results.iter().filter(|r| r["ok"] == true).count();
    let mut out = json!({"ok": ok_count > 0, "working": format!("{} of {}", ok_count, results.len()), "services": results});
    if ok_count == 0 {
        out["tip"] = json!("No AI service is working right now. If Gemini says \"busy\", wait 1–2 minutes. Add free backup keys (GROQ_API_KEY, MISTRAL_API_KEY) in .env so the app keeps working.");
    } else if a.cfg.backups.is_empty() {
        out["tip"] = json!("Tip: add a free GROQ_API_KEY or MISTRAL_API_KEY in .env as a backup for busy times.");
    }
    util::json(200, &out, None)
}

/* ---------- one-shot helpers used by schemes and the pesticide / fertiliser check ---------- */
pub struct Grounded {
    pub text: String,
    pub sources: Vec<(String, String)>,
    pub queries: Vec<String>,
    pub model: String,
}

async fn gemini_search_once(model: &str, key: &str, system: &str, prompt: &str, tools: bool, no_thinking: bool) -> Result<Grounded, AiErr> {
    let a = app();
    let cfg = generation_config(model, "search", false, None, no_thinking);
    let mut payload = json!({"contents": [{"role": "user", "parts": [{"text": prompt}]}], "systemInstruction": {"parts": [{"text": system}]}, "generationConfig": cfg});
    if tools {
        payload["tools"] = json!([{"google_search": {}}]);
    }
    let r = a
        .net
        .client
        .post(format!("{}/v1beta/models/{}:generateContent", a.cfg.gemini_base, model))
        .header("content-type", "application/json")
        .header("x-goog-api-key", key)
        .body(payload.to_string())
        .timeout(Duration::from_millis(first_byte_ms("search", false)))
        .send()
        .await
        .map_err(|e| net_err(&e))?;
    let status = r.status().as_u16();
    let ok = r.status().is_success();
    let txt = r.text().await.map_err(|e| net_err(&e))?;
    if !ok {
        let mut e = upstream_error("gemini", status, &txt, model);
        e.no_thinking = status == 400 && RE_THINK.is_match(&txt);
        e.raw = txt;
        return Err(e);
    }
    let j: Value = serde_json::from_str(&txt).map_err(|_| AiErr::plain("gemini sent an unreadable answer"))?;
    let c = j.pointer("/candidates/0").cloned().unwrap_or(Value::Null);
    let text: String = c
        .pointer("/content/parts")
        .and_then(|p| p.as_array())
        .map(|ps| {
            ps.iter()
                .filter(|p| p.get("text").and_then(|t| t.as_str()).map(|t| !t.is_empty()).unwrap_or(false) && !truthy(p.get("thought")))
                .map(|p| util::gs(p, "text"))
                .collect()
        })
        .unwrap_or_default();
    let gm = c.get("groundingMetadata").cloned().unwrap_or(Value::Null);
    let sources = gm
        .get("groundingChunks")
        .and_then(|g| g.as_array())
        .map(|l| l.iter().filter_map(|g| g.get("web").map(|w| (util::gs(w, "uri"), util::gs(w, "title")))).collect())
        .unwrap_or_default();
    let queries = gm.get("webSearchQueries").and_then(|q| q.as_array()).map(|l| l.iter().map(util::s).collect()).unwrap_or_default();
    Ok(Grounded { text, sources, queries, model: model.into() })
}

/// One Gemini answer with Google Search grounding (sources come back with it).
pub async fn gemini_search(system: &str, prompt: &str) -> Result<Grounded, AiErr> {
    let a = app();
    if a.cfg.gemini_keys.is_empty() {
        return Err(AiErr::coded("no_gemini", "no_gemini"));
    }
    let models: Vec<String> = list_gemini_models().await.into_iter().filter(|m| !a.ai.is_bad_model(m)).collect();
    let order: Vec<String> = models.iter().filter(|m| !m.contains("lite")).chain(models.iter().filter(|m| m.contains("lite"))).cloned().collect();
    let mut last: Option<AiErr> = None;
    let mut refused = 0;
    for model in &order {
        for key in a.cfg.gemini_keys.iter().filter(|k| !a.ai.bad_key(k)) {
            let mut r = gemini_search_once(model, key, system, prompt, true, false).await;
            if matches!(&r, Err(e) if e.no_thinking) {
                r = gemini_search_once(model, key, system, prompt, true, true).await;
            }
            match r {
                Ok(g) => return Ok(g),
                Err(e) => {
                    let st = e.status;
                    last = Some(e);
                    if st == 400 || st == 403 {
                        refused += 1;
                    }
                    if st == 404 {
                        break;
                    }
                }
            }
        }
    }
    let mut e = last.unwrap_or_else(|| AiErr::plain("search failed"));
    e.search_refused = refused > 0;
    Err(e)
}

/// A plain (not grounded) answer from whichever AI works: Gemini, then the backups.
pub async fn plain_ai(system: &str, prompt: &str) -> Result<String, AiErr> {
    let a = app();
    let body = AiBody::simple(system, prompt, "guide");
    let run = Run::new(None);
    let mut last: Option<AiErr> = None;
    let mut provs: Vec<Option<usize>> = Vec::new();
    if !a.cfg.gemini_keys.is_empty() {
        provs.push(None);
    }
    for i in 0..a.cfg.backups.len() {
        provs.push(Some(i));
    }
    for p in provs {
        let mut out = String::new();
        let r = {
            let mut cb = |t: &str| out.push_str(t);
            match p {
                None => gemini_provider(&body, &mut cb, &run).await,
                Some(i) => openai_provider(&body, &mut cb, Some(&run), &a.cfg.backups[i]).await,
            }
        };
        match r {
            Ok(()) => {
                if !out.is_empty() {
                    return Ok(out);
                }
            }
            Err(e) => last = Some(e),
        }
    }
    Err(last.unwrap_or_else(|| AiErr::plain("AI not available")))
}

/// Pull the JSON object out of an AI answer (with or without ``` fences).
pub fn extract_json(t: &str) -> Option<Value> {
    static FENCE: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"```(?:json)?\s*([\s\S]*?)```"));
    let mut t = t.to_string();
    if let Some(c) = FENCE.captures(&t) {
        t = c[1].to_string();
    }
    let a = t.find('{')?;
    let b = t.rfind('}')?;
    if b < a {
        return None;
    }
    serde_json::from_str(&t[a..=b]).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(role: &str, content: &str) -> Msg {
        Msg { role: role.into(), content: content.into() }
    }

    #[test]
    fn newest_models_get_thinking_level_and_no_sampling() {
        let schema = json!({"type": "object", "properties": {"a": {"type": "string"}}, "required": ["a"]});
        let c = generation_config("gemini-flash-latest", "vision", true, Some(&schema), false);
        let t = AICONF.task("vision");
        assert_eq!(c["thinkingConfig"]["thinkingLevel"], json!(t.thinking_level));
        assert!(c.get("temperature").is_none() && c.get("topP").is_none(), "3.x models must not get sampling settings");
        assert!(c["thinkingConfig"].get("thinkingBudget").is_none());
        assert_eq!(c["maxOutputTokens"], json!(t.max_output_tokens));
        assert_eq!(c["responseMimeType"], json!("application/json"));
        assert_eq!(c["responseJsonSchema"], schema);
        let v = generation_config("gemini-3.8-flash", "chat", false, None, false);
        assert_eq!(v["thinkingConfig"]["thinkingLevel"], json!(AICONF.task("chat").thinking_level));
        assert!(v.get("responseMimeType").is_none() && v.get("responseJsonSchema").is_none());
    }

    #[test]
    fn lite_models_are_capped() {
        let c = generation_config("gemini-flash-lite-latest", "vision", false, None, false);
        let want = aiconf::cap_level(&AICONF.task("vision").thinking_level, &AICONF.lite_max_thinking).to_string();
        assert_eq!(c["thinkingConfig"]["thinkingLevel"], json!(want));
        assert_ne!(want, "high", "lite models never think at the highest level");
    }

    #[test]
    fn older_models_keep_budget_and_sampling() {
        let t = AICONF.task("json");
        let c = generation_config("gemini-2.5-flash", "json", true, None, false);
        assert_eq!(c["temperature"], json!(t.temperature));
        assert_eq!(c["topP"], json!(t.top_p));
        assert_eq!(c["thinkingConfig"]["thinkingBudget"], json!(t.thinking_budget));
        assert!(c["thinkingConfig"].get("thinkingLevel").is_none());
        assert!(c.get("responseJsonSchema").is_none());
        let lite = generation_config("gemini-2.5-flash-lite", "json", false, None, false);
        assert!(lite.get("thinkingConfig").is_none() && lite.get("temperature").is_some());
    }

    #[test]
    fn no_thinking_retry_and_unknown_task() {
        assert!(generation_config("gemini-flash-latest", "guide", false, None, true).get("thinkingConfig").is_none());
        assert!(generation_config("gemini-2.5-flash", "guide", false, None, true).get("thinkingConfig").is_none());
        let unknown = generation_config("gemini-flash-latest", "nope", false, None, false);
        assert_eq!(unknown["maxOutputTokens"], json!(AICONF.task("chat").max_output_tokens));
    }

    #[test]
    fn normalise_alternates_and_ends_with_the_farmer() {
        let out = normalise(&[
            msg("assistant", "hello"),
            msg("user", "a"),
            msg("user", "b"),
            msg("assistant", ""),
            msg("assistant", "answer"),
            msg("user", "c"),
            msg("assistant", "half"),
        ]);
        let roles: Vec<&str> = out.iter().map(|m| m.role.as_str()).collect();
        assert_eq!(roles, ["user", "assistant", "user"]);
        assert_eq!(out[0].content, "a\n\nb");
        assert_eq!(out[2].content, "c");
        assert!(normalise(&[msg("assistant", "only")]).is_empty());
        assert_eq!(normalise(&[msg("system", "x")])[0].role, "user");
    }
}
