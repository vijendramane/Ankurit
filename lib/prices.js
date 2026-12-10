/* Ankurit — online SELLING prices (never MRP) of a pesticide / fertiliser, verified on each shop's own product page.

   How a price gets in:
   1. Candidate product pages come from (a) Google Search through Gemini and (b) the search of agri shops that run on Shopify.
   2. Each page is fetched by the server (safe fetch: https only, public internet addresses only, size and time limits).
   3. The selling price is read from the page's own structured data — Shopify variant data (price, not compare_at_price),
      schema.org Product offers (JSON-LD / microdata), og:price / product:sale_price meta tags. If a page has none of these,
      a price the search found is accepted only if the page itself shows it next to ₹ and not as MRP / struck-out price.
   4. The page must be about this product (brand name in the product title) or the same technical with the same strength.
   5. Pack size is read from the variant / title (150 ml, 1 ltr, 30 ml × 5, pack of 2 …) to give price per litre / kg.
   Anything that cannot be verified is dropped — a wrong price is worse than no price. */
'use strict';
const http = require('http'), https = require('https'), dns = require('dns'), net = require('net'), zlib = require('zlib');
const AI = require('./agri-inputs');

const UA = 'Mozilla/5.0 (compatible; AnkuritPriceCheck/1.0; +https://github.com/vijendramane/Ankurit)';
/* tests only: "localhost:4100" lets the test shop server on this machine through. Never set this on a real server. */
const TEST_ALLOW = String(process.env.PRICE_TEST_ALLOW || '').split(',').map(function(s){ return s.trim().toLowerCase(); }).filter(Boolean);
const TEST_HOSTS = TEST_ALLOW.map(function(s){ return s.split(':')[0]; });
const DEFAULT_STORES = 'www.bighaat.com,katyayaniorganics.com,krishisevakendra.in,agriplexindia.com';
const STORES = String(process.env.PRICE_STORES == null ? DEFAULT_STORES : process.env.PRICE_STORES).split(',').map(function(s){ return s.trim().toLowerCase().replace(/^https?:\/\//, '').replace(/\/.*$/, ''); }).filter(Boolean);
/* not shops (B2B "get latest price" quotes, news, video, government, encyclopaedias) */
const NOT_SHOP = /(^|\.)(indiamart\.com|tradeindia\.com|exportersindia\.com|justdial\.com|alibaba\.com|made-in-china\.com|dial4trade\.com|sulekha\.com|olx\.in|quikr\.com|youtube\.com|youtu\.be|facebook\.com|instagram\.com|twitter\.com|x\.com|wikipedia\.org|wikimedia\.org|researchgate\.net|scribd\.com|quora\.com|reddit\.com|pinterest\.com|linkedin\.com|blogspot\.com|wordpress\.com|medium\.com|krishijagran\.com|agrowon\.com|gov\.in|nic\.in|icar\.org\.in|ac\.in|edu|google\.com|vertexaisearch\.cloud\.google\.com)$/i;

/* ---------- safe fetch ---------- */
function v4private(ip){
  const p = ip.split('.').map(Number); if(p.length !== 4 || p.some(function(x){ return !(x >= 0 && x <= 255); })) return true;
  const a = p[0], b = p[1];
  return a === 0 || a === 10 || a === 127 || (a === 100 && b >= 64 && b <= 127) || (a === 169 && b === 254) || (a === 172 && b >= 16 && b <= 31) ||
    (a === 192 && (b === 168 || b === 0)) || (a === 198 && (b === 18 || b === 19 || b === 51)) || (a === 203 && b === 0) || a >= 224;
}
function privateIp(ip){
  ip = String(ip || '').replace(/^\[|\]$/g, '').toLowerCase();
  if(net.isIPv4(ip)) return v4private(ip);
  if(!net.isIPv6(ip)) return true;
  const m = ip.match(/^(?:::ffff:|64:ff9b::)(\d+\.\d+\.\d+\.\d+)$/); if(m) return v4private(m[1]);
  return /^(::|fc|fd|fe[89ab]|ff|2001:0*db8:|2002:|2001:0*:|100:)/.test(ip);
}
function testHost(h){ return TEST_HOSTS.indexOf(String(h).toLowerCase()) > -1; }
function urlAllowed(x){
  if(typeof x === 'string'){ try{ x = new URL(x); }catch(e){ return false; } }
  if(TEST_ALLOW.indexOf(x.host.toLowerCase()) > -1) return true;
  if(x.protocol !== 'https:' || (x.port && x.port !== '443') || x.username || x.password) return false;
  const h = x.hostname.toLowerCase().replace(/^\[|\]$/g, '');
  if(net.isIP(h) || h.indexOf('.') < 0 || /(^|\.)(localhost|local|internal|lan|home|corp|intranet)$/.test(h)) return false;
  return true;
}
function safeLookup(host, opts, cb){
  if(typeof opts === 'function'){ cb = opts; opts = {}; }
  dns.lookup(host, {all: true}, function(err, list){
    if(err) return cb(err);
    if(!list || !list.length) return cb(new Error('no address'));
    if(!testHost(host) && list.some(function(a){ return privateIp(a.address); })) return cb(Object.assign(new Error('blocked address'), {code: 'EBLOCKED'}));
    if(opts && opts.all) return cb(null, list);
    cb(null, list[0].address, list[0].family);
  });
}
/* GET a public page. Never throws: {ok, status, url, type, text, error}. */
function safeGet(url, o){
  o = o || {};
  const max = o.maxBytes || 3000000, deadline = Date.now() + (o.timeout || 8000), maxHops = o.redirects == null ? 4 : o.redirects;
  return new Promise(function(resolve){
    let done = false, hops = 0;
    function finish(r){ if(!done){ done = true; resolve(r); } }
    function go(u){
      let x; try{ x = new URL(u); }catch(e){ return finish({ok: false, error: 'bad_url'}); }
      if(!urlAllowed(x)) return finish({ok: false, error: 'blocked_url', url: x.href});
      const left = deadline - Date.now(); if(left < 50) return finish({ok: false, error: 'timeout', url: x.href});
      const lib = x.protocol === 'https:' ? https : http;
      let req;
      try{
        req = lib.request(x, {method: 'GET', agent: false, lookup: safeLookup, timeout: left, headers: {'user-agent': UA, 'accept': o.accept || 'text/html,application/xhtml+xml,application/json;q=0.9,*/*;q=0.5',
          'accept-encoding': 'gzip, deflate, br', 'accept-language': 'en-IN,en;q=0.9,hi;q=0.6'}}, function(res){
          const st = res.statusCode || 0;
          if(st >= 300 && st < 400 && res.headers.location){
            res.resume(); if(++hops > maxHops) return finish({ok: false, error: 'redirects', url: x.href});
            let nx; try{ nx = new URL(res.headers.location, x).href; }catch(e){ return finish({ok: false, error: 'bad_redirect'}); }
            return go(nx);
          }
          const enc = String(res.headers['content-encoding'] || '').toLowerCase().trim();
          let s = res;
          try{ if(enc === 'gzip' || enc === 'x-gzip') s = res.pipe(zlib.createGunzip()); else if(enc === 'br') s = res.pipe(zlib.createBrotliDecompress()); else if(enc === 'deflate') s = res.pipe(zlib.createInflate()); }catch(e){ return finish({ok: false, error: 'decode'}); }
          const chunks = []; let size = 0, cut = false;
          s.on('data', function(c){ if(cut) return; size += c.length; chunks.push(c); if(size >= max){ cut = true; try{ req.destroy(); }catch(e){} end(); } });
          s.on('end', end); s.on('error', function(){ if(chunks.length) end(); else finish({ok: false, error: 'decode', url: x.href}); });
          function end(){ finish({ok: st >= 200 && st < 300, status: st, url: x.href, type: String(res.headers['content-type'] || ''), text: Buffer.concat(chunks).toString('utf8'), truncated: cut}); }
        });
      }catch(e){ return finish({ok: false, error: 'request', url: x.href}); }
      req.on('timeout', function(){ req.destroy(); finish({ok: false, error: 'timeout', url: x.href}); });
      req.on('error', function(e){ finish({ok: false, error: e && e.code === 'EBLOCKED' ? 'blocked_address' : 'network', url: x.href}); });
      req.end();
    }
    go(url);
  });
}

/* ---------- small parsers ---------- */
function num(v){
  if(v && typeof v === 'object') v = v.amount != null ? v.amount : (v.value != null ? v.value : v.price);
  if(typeof v === 'number') return isFinite(v) ? v : NaN;
  const s = String(v == null ? '' : v).replace(/[₹,\s]|rs\.?|inr/gi, '');
  return /^\d+(\.\d+)?$/.test(s) ? parseFloat(s) : NaN;
}
function decode(s){ return String(s || '').replace(/&amp;/g, '&').replace(/&quot;/g, '"').replace(/&#0?39;|&apos;/g, "'").replace(/&lt;/g, '<').replace(/&gt;/g, '>').replace(/&nbsp;/g, ' ').replace(/&#(\d+);/g, function(m, d){ return String.fromCharCode(+d); }).replace(/&#x([0-9a-f]+);/gi, function(m, h){ return String.fromCharCode(parseInt(h, 16)); }); }
function strip(html){ return decode(String(html || '').replace(/<script[\s\S]*?<\/script>|<style[\s\S]*?<\/style>/gi, ' ').replace(/<[^>]+>/g, ' ')).replace(/\s+/g, ' ').trim(); }
function attr(tag, name){ const m = tag.match(new RegExp('\\s' + name + '\\s*=\\s*("([^"]*)"|\'([^\']*)\'|([^\\s>]+))', 'i')); return m ? decode(m[2] != null ? m[2] : (m[3] != null ? m[3] : m[4])) : null; }

/* "150 ml", "1 ltr", "500 gms", "30 ml × 5", "Coragen 60ml (Pack of 8)", "1600 gms (pack of 800 gms × 2)", "45 kg bag" → {qty in ml or g, unit, label} */
function parsePack(text){
  const s = String(text || '').toLowerCase().replace(/(\d),(\d{3})/g, '$1$2');
  const m = s.match(/(\d+(?:\.\d+)?)\s*(ml|millilit(?:re|er)s?|l|lit(?:re|er)s?|ltrs?|lt|g|gm|gms|grams?|gram|kgs?|kilo(?:gram)?s?)(?![a-z])(?:\s*(?:x|×|\*)\s*(\d{1,3})(?!\d)(?!\s*(?:ml|l\b|g\b|kg|gm|ltr|lit)))?/);
  if(!m) return null;
  let q = parseFloat(m[1]); const u = m[2];
  const liquid = /^(ml|milli|l|lit|ltr|lt)/.test(u) || u === 'l';
  if(/^(l|lit|ltr|lt)/.test(u) && !/^milli/.test(u)) q *= 1000;
  if(/^(kg|kilo)/.test(u)) q *= 1000;
  let mult = m[3] ? parseInt(m[3], 10) : 1;
  if(mult === 1){ const pk = s.slice(m.index).match(/pack\s*of\s*(\d{1,3})(?!\d)(?!\s*(?:ml|l\b|g\b|kg|gm|ltr|lit))/); if(pk) mult = parseInt(pk[1], 10) || 1; }
  q *= mult;
  if(!(q > 0) || q > 5e6) return null;
  const unit = liquid ? 'ml' : 'g';
  return {qty: Math.round(q * 100) / 100, unit: unit, label: fmtQty(q, unit)};
}
function fmtQty(q, unit){ if(q >= 1000) return (Math.round(q / 10) / 100) + (unit === 'ml' ? ' L' : ' kg'); return (Math.round(q * 10) / 10) + (unit === 'ml' ? ' ml' : ' g'); }

/* ---------- what are we looking for ---------- */
const STOP = /^(insecticides?|fungicides?|herbicides?|weedicides?|pesticides?|acaricides?|miticides?|nematicides?|bactericides?|fertili[sz]ers?|plant|growth|regulators?|liquid|powder|granules?|granular|bottle|bag|pack|packet|ml|ltr|litre|liter|lit|kg|kgs|gm|gms|grams?|sc|ec|wp|wg|wdg|sg|sl|od|zc|cs|gr|cg|ew|me|fs|ds|the|and|of|for|with|new|original|genuine|buy|online|price|best|fmc|bayer|syngenta|upl|basf|corteva|dhanuka|rallis|tata|godrej|iffco|coromandel|crystal|sumitomo|adama|nichino|insecticide|india|ltd|limited|pvt|agro|agri|agritech|chemicals?|crop|science|sciences|care|organics?|technical|tech|w\/w|w\/v|ww|wv|neem|coated|bags?)$/i;
function brandTokens(name){
  return AI.norm(name).replace(/[^a-z0-9\u0900-\u097f ]+/g, ' ').split(' ').filter(function(w){
    return w.length >= 3 && !STOP.test(w) && !/^\d/.test(w) && !AI.detectActives(w).length && !/^(chlorantranil|emamect|imidaclo|thiameth|mancoz|carbend|copper|sulphur)/.test(w);
  }).slice(0, 4);
}
function gradeOf(text){ const m = String(text || '').match(/\b(\d{1,2})\s*[:\-]\s*(\d{1,2})\s*[:\-]\s*(\d{1,2})(?:\s*[:\-]\s*(\d{1,2}))?\b/); return m ? [m[1], m[2], m[3]].concat(m[4] ? [m[4]] : []).map(Number).join('-') : ''; }
function buildWant(q, tech, kind){
  const actives = AI.detectActives(tech || '').length ? AI.detectActives(tech) : AI.detectActives(q || '');
  const fert = kind === 'fertilizer' || (!actives.length && AI.looksFertilizer(q + ' ' + tech));
  const qTokens = brandTokens(q);
  const tokens = fert ? qTokens.filter(function(w){ return !/^(urea|dap|mop|ssp|npk|potash|muriate|single|super|phosphate|sulphate|sulfate|nitrate|zinc|magnesium|calcium|boron|ammonium|water|soluble)$/.test(w); }) : qTokens;
  const grade = gradeOf(q) || gradeOf(tech) || (/\burea\b/i.test(q + ' ' + tech) ? 'urea' : (/\bdap\b|di[\s-]*ammonium/i.test(q + ' ' + tech) ? '18-46-0' : ''));
  return {q: String(q || ''), tech: String(tech || ''), tokens: tokens, actives: actives.map(function(a){ return {n: a.n, pct: a.pct}; }), fert: fert, grade: fert ? grade : ''};
}
function techSnippet(desc){
  const m = String(desc || '').match(/(technical\s*(?:name|content|composition)?|composition|active\s*ingredients?|chemical\s*(?:name|composition)|technical)\s*[:\-–]?\s*([^\n|]{3,140})/i);
  return m ? m[2] : String(desc || '').slice(0, 400);
}
/* 'exact' = this product (brand in the product title); 'same' = same technical(s) and strength, other brand; null = not it */
function matchKind(name, desc, want){
  const nm = AI.norm(name);
  if(want.fert){
    const g = gradeOf(name) || (/\burea\b/.test(nm) && !/phosphate|nano|liquid|17\s*[-:]\s*44/.test(nm) ? 'urea' : '');
    const brand = want.tokens.length > 0 && want.tokens.every(function(w){ return nm.indexOf(w) > -1; });
    if(want.grade && g === want.grade) return brand || !want.tokens.length ? 'exact' : 'same';
    if(!want.grade && brand) return 'exact';
    return null;
  }
  const pageActs = AI.detectActives(name + ' ' + techSnippet(desc));
  const strengthClash = want.actives.some(function(a){ return a.pct != null && pageActs.some(function(p){ return p.n === a.n && p.pct != null && Math.abs(p.pct - a.pct) > 0.05; }); });
  const otherActs = pageActs.filter(function(p){ return !want.actives.some(function(a){ return a.n === p.n; }); });
  const brand = want.tokens.length > 0 && want.tokens.every(function(w){ return nm.indexOf(w) > -1; });
  if(brand && !strengthClash && !(want.actives.length && otherActs.length && !pageActs.some(function(p){ return want.actives.some(function(a){ return a.n === p.n; }); }))) return 'exact';
  if(!want.actives.length || strengthClash || otherActs.length) return null;
  const all = want.actives.every(function(a){ return pageActs.some(function(p){ return p.n === a.n && (a.pct == null ? true : (p.pct != null && Math.abs(p.pct - a.pct) <= 0.05)); }); });
  return all ? 'same' : null;
}

/* ---------- reading prices from a page ---------- */
function ldBlocks(html){
  const out = [], re = /<script[^>]*type\s*=\s*["']?application\/ld\+json["']?[^>]*>([\s\S]*?)<\/script>/gi; let m;
  while((m = re.exec(html))){ try{ out.push(JSON.parse(m[1].trim().replace(/[\u0000-\u001f]+/g, ' '))); }catch(e){} }
  return out;
}
function walk(o, fn, d){ d = d || 0; if(!o || d > 9) return; if(Array.isArray(o)){ o.forEach(function(x){ walk(x, fn, d + 1); }); return; } if(typeof o !== 'object') return; fn(o); for(const k in o){ if(o[k] && typeof o[k] === 'object') walk(o[k], fn, d + 1); } }
function typeIs(o, t){ const v = o['@type']; return v === t || (Array.isArray(v) && v.indexOf(t) > -1); }
function availOf(v){ v = String(v || ''); if(!v) return null; return !/outofstock|soldout|discontinued/i.test(v); }
/* offers from schema.org data: [{name, price, mrp, avail}] */
function ldOffers(blocks){
  const prods = [];
  blocks.forEach(function(b){ walk(b, function(o){ if(typeIs(o, 'Product') || typeIs(o, 'ProductGroup')) prods.push(o); }); });
  const out = []; let pname = '', pdesc = '';
  prods.forEach(function(p){
    const nm = decode(String(p.name || '')); if(nm && !pname) pname = nm; if(p.description && !pdesc) pdesc = decode(String(p.description));
    let offers = p.offers; if(!offers) return; if(!Array.isArray(offers)) offers = [offers];
    offers.forEach(function(of){
      if(!of || typeof of !== 'object') return;
      if(of.priceCurrency && !/inr|₹|rs/i.test(String(of.priceCurrency))) return;
      let price = num(of.price), mrp = NaN;
      const specs = [].concat(of.priceSpecification || []);
      specs.forEach(function(sp){ if(!sp || typeof sp !== 'object') return; const tp = String(sp.priceType || ''); const v = num(sp.price);
        if(/ListPrice|StrikethroughPrice|MSRP/i.test(tp)) mrp = v; else if(/SalePrice/i.test(tp) || (!tp && isNaN(price))) price = v; });
      if(isNaN(price) && typeIs(of, 'AggregateOffer')){ price = num(of.lowPrice); if(!(price > 0)) return; out.push({name: nm, prod: nm, price: price, mrp: NaN, avail: availOf(of.availability), aggregate: true}); return; }
      if(!(price > 0)) return;
      const on = decode(String(of.name || ''));
      out.push({name: on && on !== nm ? (on.toLowerCase().indexOf(nm.toLowerCase()) > -1 ? on : nm + ' ' + on) : nm, prod: nm, price: price, mrp: mrp, avail: availOf(of.availability), sku: of.sku || p.sku || ''});
    });
  });
  const real = out.filter(function(x){ return !x.aggregate; });
  return {name: pname, desc: pdesc, offers: real.length ? real : out};
}
function metaMap(html){
  const m = {}, re = /<meta\b[^>]*>/gi; let t;
  while((t = re.exec(html))){ const k = (attr(t[0], 'property') || attr(t[0], 'name') || attr(t[0], 'itemprop') || '').toLowerCase(), v = attr(t[0], 'content'); if(k && v != null && m[k] == null) m[k] = v; }
  return m;
}
function microOffers(html){
  const out = [], re = /<[a-z]+\b[^>]*itemprop\s*=\s*["']price["'][^>]*>/gi; let t;
  while((t = re.exec(html))){ let v = attr(t[0], 'content'); if(v == null){ const after = html.slice(t.index + t[0].length, t.index + t[0].length + 40); v = (after.match(/^\s*([₹\d.,\s]+)</) || [])[1]; } const p = num(v); if(p > 0) out.push(p); }
  const nm = (html.match(/<[a-z]+\b[^>]*itemprop\s*=\s*["']name["'][^>]*>([^<]{3,200})</i) || [])[1];
  return {prices: out, name: nm ? decode(nm).trim() : ''};
}
/* Next.js / headless shop data: find the product object (its title matches) and its variants */
const SELLK = /^(?:selling_?price|sale_?price|special_?price|offer_?price|discounted_?price|final_?price|effective_?price|our_?price|price)$/i;
const MRPK = /^(?:mrp|max_?retail_?price|compare_?at_?price|list_?price|original_?price|regular_?price|strike_?price|old_?price|was_?price|actual_?price)$/i;
function nextOffers(html, want){
  const m = html.match(/<script[^>]*id\s*=\s*["']__NEXT_DATA__["'][^>]*>([\s\S]*?)<\/script>/i); if(!m) return null;
  let j; try{ j = JSON.parse(m[1]); }catch(e){ return null; }
  let best = null;
  walk(j, function(o){
    if(best) return;
    const title = o.title || o.name || o.productName || o.product_name; if(typeof title !== 'string' || title.length < 3) return;
    const kids = o.variants || o.skus || o.packs || o.sizes || o.variantList || o.product_variants;
    const rows = [];
    (Array.isArray(kids) ? kids : (kids && Array.isArray(kids.nodes) ? kids.nodes : (kids && Array.isArray(kids.edges) ? kids.edges.map(function(e){ return e && e.node; }) : []))).concat([o]).forEach(function(v){
      if(!v || typeof v !== 'object') return;
      let sell = NaN, mrp = NaN, sk = null;
      Object.keys(v).forEach(function(k){ if(SELLK.test(k) && k.toLowerCase() !== 'price'){ const x = num(v[k]); if(x > 0){ sell = x; sk = k; } } });
      if(isNaN(sell) && v.price != null){ sell = num(v.price); }
      Object.keys(v).forEach(function(k){ if(MRPK.test(k)){ const x = num(v[k]); if(x > 0) mrp = x; } });
      if(!(sell > 0) || sell > 500000 || (mrp > 0 && sell > mrp)) return;
      const label = [v.title, v.name, v.size, v.pack_size, v.packSize, v.variant_name, v.option1, v.label, v.weight, v.quantity].filter(function(x){ return typeof x === 'string' || typeof x === 'number'; }).join(' ');
      rows.push({name: v === o ? title : (title + ' ' + label), price: sell, mrp: mrp, avail: v.available === false || v.inStock === false || v.in_stock === false ? false : (v.available === true || v.inStock === true ? true : null)});
    });
    if(!rows.length) return;
    const vr = rows.filter(function(r){ return r.name !== title; });
    if(matchKind(title, String(o.description || o.descriptionHtml || o.technical || o.composition || ''), want)) best = {name: title, desc: strip(String(o.description || o.descriptionHtml || '')), offers: (vr.length ? vr : rows).map(function(r){ r.prod = title; return r; })};
  });
  return best;
}
/* Is this number shown on the page as the price (next to ₹) and NOT as MRP / struck-out price? */
function indian(n){ const s = String(Math.round(n)); if(s.length <= 3) return s; const last = s.slice(-3), rest = s.slice(0, -3); return rest.replace(/\B(?=(\d{2})+(?!\d))/g, ',') + ',' + last; }
function seenAsPrice(html, price){
  if(!(price > 0)) return false;
  const body = String(html).replace(/<script[\s\S]*?<\/script>|<style[\s\S]*?<\/style>/gi, ' ');
  const whole = Math.round(price) === price;
  const forms = (whole ? [indian(price), String(price)] : [String(price)]).concat([price.toFixed(2), indian(Math.floor(price)) + '.' + price.toFixed(2).split('.')[1]]).filter(function(v, i, a){ return a.indexOf(v) === i; });
  for(const f of forms){
    let i = -1;
    while((i = body.indexOf(f, i + 1)) > -1){
      const prev = body.charAt(i - 1), next = body.charAt(i + f.length), next2 = body.slice(i + f.length, i + f.length + 2);
      if(/[\d,.]/.test(prev) || /\d/.test(next) || /^[.,]\d/.test(next2)) continue;
      const before = body.slice(Math.max(0, i - 90), i).toLowerCase();
      if(!/(₹|rs\.?|inr|&#8377;|&#x20b9;)\s*(?:<[^>]*>\s*)*$/.test(before)) continue;
      if(/(mrp|m\.r\.p|maximum retail|compare|strike|<del\b|<s\b|<strike\b|line-through|old[-_ ]?price|was[-_ ]?price|regular[-_ ]?price|list[-_ ]?price|actual[-_ ]?price)/.test(before.slice(-70))) continue;
      return true;
    }
  }
  return false;
}
function pageTitle(html, meta){ return decode(meta['og:title'] || meta['twitter:title'] || (html.match(/<title[^>]*>([^<]*)<\/title>/i) || [])[1] || (html.match(/<h1[^>]*>([\s\S]*?)<\/h1>/i) || [])[1] || '').replace(/<[^>]+>/g, '').replace(/\s+/g, ' ').trim(); }

/* All offers we can read from one product page: {name, desc, method, offers:[{name, price, mrp, avail}]} */
function extract(html, want, aiOffer){
  const meta = metaMap(html), title = pageTitle(html, meta), mdesc = meta['og:description'] || meta['description'] || '';
  const ld = ldOffers(ldBlocks(html));
  if(ld.offers.length){
    let offers = ld.offers;
    /* some shops put the MRP in schema data — if the search saw a lower selling price that the page also shows, use it */
    if(aiOffer && aiOffer.price > 0 && aiOffer.mrp > aiOffer.price && offers.length === 1 && Math.abs(offers[0].price - aiOffer.mrp) < 1 && seenAsPrice(html, aiOffer.price))
      offers = [{name: offers[0].name, prod: offers[0].prod, price: aiOffer.price, mrp: offers[0].price, avail: offers[0].avail}];
    return {name: ld.name || title, desc: strip(ld.desc || mdesc), method: 'json-ld', offers: offers};
  }
  const sale = num(meta['product:sale_price:amount']), og = num(meta['og:price:amount'] != null ? meta['og:price:amount'] : meta['product:price:amount']);
  if(sale > 0 || og > 0){
    const cur = meta['og:price:currency'] || meta['product:price:currency'] || 'INR';
    if(/inr/i.test(cur)) return {name: title, desc: strip(mdesc), method: 'meta', offers: [{name: title, price: sale > 0 ? sale : og, mrp: sale > 0 && og > sale ? og : NaN, avail: meta['product:availability'] || meta['og:availability'] ? availOf(meta['product:availability'] || meta['og:availability']) : null}]};
  }
  const mi = microOffers(html);
  if(mi.prices.length) return {name: mi.name || title, desc: strip(mdesc), method: 'microdata', offers: [{name: mi.name || title, price: mi.prices[0], mrp: NaN, avail: null}]};
  const nx = nextOffers(html, want); if(nx && nx.offers.length) return {name: nx.name, desc: nx.desc || strip(mdesc), method: 'next', offers: nx.offers};
  if(aiOffer && aiOffer.price > 0){
    const hasMrpWord = /\bm\.?\s?r\.?\s?p\b|maximum retail/i.test(html);
    if(seenAsPrice(html, aiOffer.price) && (!hasMrpWord || (aiOffer.mrp > aiOffer.price && html.indexOf(indian(aiOffer.mrp)) > -1)))
      return {name: title, desc: strip(mdesc) + ' ' + strip(html).slice(0, 3000), method: 'page-text', offers: [{name: (aiOffer.title || title) + ' ' + (aiOffer.pack || ''), price: aiOffer.price, mrp: aiOffer.mrp > aiOffer.price ? aiOffer.mrp : NaN, avail: aiOffer.in_stock === false ? false : null}]};
  }
  return {name: title, desc: strip(mdesc), method: '', offers: []};
}

/* ---------- Shopify shops ---------- */
const notShopify = new Map();
function shopifyHandle(u){ try{ const x = new URL(u); const m = x.pathname.match(/\/products\/([a-z0-9][a-z0-9\-_.%]*)/i); return m ? {origin: x.origin, handle: m[1].replace(/\.(js|json|html)$/i, ''), variant: x.searchParams.get('variant')} : null; }catch(e){ return null; } }
async function shopifyProduct(origin, handle, timeout){
  const r = await safeGet(origin + '/products/' + handle + '.js', {timeout: timeout || 7000, maxBytes: 1500000, accept: 'application/json'});
  if(!r.ok || !/json|javascript/i.test(r.type)) return null;
  let j; try{ j = JSON.parse(r.text); }catch(e){ return null; }
  if(!j || !Array.isArray(j.variants) || !j.title) return null;
  const div = typeof (j.variants[0] && j.variants[0].price) === 'number' ? 100 : 1;   /* Shopify .js prices are numbers in paise; .json gives "445.00" strings */
  return {name: decode(j.title), desc: strip(j.description || ''), vendor: j.vendor || '', url: origin + '/products/' + handle, method: 'shopify',
    offers: j.variants.map(function(v){ const p = num(v.price) / div, c = num(v.compare_at_price) / div; return {name: decode(j.title) + ' ' + decode(v.title || v.option1 || ''), variantTitle: decode(v.title || ''), price: p, mrp: c > p ? c : NaN, avail: v.available !== false, id: v.id}; }).filter(function(o){ return o.price > 0; })};
}
async function shopifySearch(host, term, timeout){
  const until = notShopify.get(host); if(until && until > Date.now()) return [];
  const r = await safeGet((TEST_ALLOW.indexOf(host) > -1 ? 'http://' : 'https://') + host + '/search/suggest.json?q=' + encodeURIComponent(term) + '&resources[type]=product&resources[limit]=6&resources[options][unavailable_products]=last', {timeout: timeout || 6000, maxBytes: 800000, accept: 'application/json'});
  let j = null; if(r.ok){ try{ j = JSON.parse(r.text); }catch(e){} }
  const list = j && j.resources && j.resources.results && j.resources.results.products;
  if(!Array.isArray(list)){ if(r.status === 404 || (r.ok && !j)) notShopify.set(host, Date.now() + 24 * 3600000); return []; }
  return list.map(function(p){ return {handle: p.handle, title: decode(p.title || ''), url: (TEST_ALLOW.indexOf(host) > -1 ? 'http://' : 'https://') + host + '/products/' + p.handle}; }).filter(function(p){ return p.handle; });
}

/* ---------- the whole search ---------- */
function hostOf(u){ try{ return new URL(u).hostname.replace(/^www\./, '').toLowerCase(); }catch(e){ return ''; } }
/* "one shop" for the 3-pages-per-shop limit (on the test machine every test shop shares one host) */
function shopKey(u){ try{ const x = new URL(u); return TEST_ALLOW.indexOf(x.host) > -1 ? x.pathname.split('/').slice(0, 3).join('/') : hostOf(u); }catch(e){ return ''; } }
const DEBUG = /^(1|true)$/i.test(process.env.PRICE_DEBUG || '');
function dbg(){ if(DEBUG) console.log.apply(console, ['[prices]'].concat([].slice.call(arguments))); }
function pool(items, n, fn){ let i = 0; return Promise.all(Array.from({length: Math.min(n, items.length)}, async function(){ while(i < items.length){ const it = items[i++]; try{ await fn(it); }catch(e){} } })); }
function aiOffersFrom(text){
  const t = String(text || ''); let j = null;
  const f = t.match(/```(?:json)?\s*([\s\S]*?)```/); const s = f ? f[1] : t; const a = s.indexOf('{'), b = s.lastIndexOf('}');
  if(a > -1 && b > a){ try{ j = JSON.parse(s.slice(a, b + 1)); }catch(e){} }
  const list = j && Array.isArray(j.offers) ? j.offers : [];
  return list.map(function(o){ return {store: String(o.store || '').slice(0, 60), url: String(o.url || ''), title: String(o.title || '').slice(0, 200), pack: String(o.pack || '').slice(0, 40), price: num(o.price), mrp: num(o.mrp), in_stock: o.in_stock}; })
    .filter(function(o){ return /^https:\/\//.test(o.url); });
}
function rowsFrom(page, url, want, method){
  const rows = [], host = hostOf(url);
  page.offers.forEach(function(of){
    if(!(of.price > 0) || of.price > 300000) return;
    const main = !of.prod || of.prod === page.name;     /* the page's own product (not a "related product" listed on it) */
    const kind = matchKind(main ? page.name + ' ' + (of.variantTitle || '') : of.name, main ? page.desc : '', want); if(!kind) return;
    const pack = parsePack(of.variantTitle) || parsePack(of.name) || (page.offers.length === 1 ? parsePack(page.name) : null);
    const per = pack ? of.price / (pack.qty / 1000) : null;
    rows.push({store: host, url: url, title: String(page.name || of.name).slice(0, 160), pack: pack ? pack.label : '', qty: pack ? pack.qty : null, unit: pack ? pack.unit : (want.fert ? 'g' : ''),
      price: Math.round(of.price * 100) / 100, mrp: of.mrp > of.price ? Math.round(of.mrp * 100) / 100 : null, off: of.mrp > of.price ? Math.round((1 - of.price / of.mrp) * 100) : null,
      perUnit: per ? Math.round(per) : null, inStock: of.avail, match: kind === 'exact' ? 'exact' : 'same', method: page.method || method});
  });
  return rows;
}

/* opts: {q, tech, kind, grounded(system, prompt) → {text, sources:[{url,title}]} | null, timeoutMs}
   → {rows, best, bestSame, checkedAt, searched:{google, shops}, note} */
async function findPrices(opts){
  const want = buildWant(opts.q, opts.tech, opts.kind), t0 = Date.now(), budget = opts.timeoutMs || 45000;
  const out = {rows: [], checkedAt: new Date().toISOString(), searched: {google: 0, shops: 0, pages: 0}, note: '', want: {tokens: want.tokens, actives: want.actives, grade: want.grade, fert: want.fert}};
  if(!want.tokens.length && !want.actives.length && !want.grade){ out.note = 'unclear'; return out; }
  const left = function(){ return budget - (Date.now() - t0); };
  const rows = [], seenUrl = new Set();
  async function takePage(url, aiOffer){
    if(seenUrl.has(url) || left() < 1500) return; seenUrl.add(url);
    const sh = shopifyHandle(url);
    if(sh){ const p = await shopifyProduct(sh.origin, sh.handle, Math.min(7000, left())); if(p){ out.searched.pages++; rowsFrom(p, p.url, want, 'shopify').forEach(function(r){ rows.push(r); }); return; } }
    const r = await safeGet(url, {timeout: Math.min(8000, left())});
    dbg('page', url, r.ok ? 'ok' : (r.error || r.status));
    if(!r.ok || !/html|xml/i.test(r.type) || NOT_SHOP.test(hostOf(r.url))) return;
    out.searched.pages++;
    const page = extract(r.text, want, aiOffer);
    const got = rowsFrom(page, r.url, want, page.method); dbg('  read', page.method || 'no price data', page.offers.length + ' offers', got.length + ' kept');
    got.forEach(function(x){ rows.push(x); });
  }
  /* (b) Shopify agri shops: search by brand and by technical */
  const terms = [];
  if(want.tokens.length) terms.push(want.tokens.join(' '));
  if(want.actives.length) terms.push(want.actives.map(function(a){ return a.n.split(/[\s(-]/)[0] + (a.pct != null ? ' ' + a.pct : ''); }).join(' '));
  else if(want.fert && want.grade) terms.push(want.grade === 'urea' ? 'urea' : want.grade.replace(/-/g, ':'));
  const shopTask = pool(STORES.slice(0, 6), 4, async function(host){
    for(const term of terms.slice(0, 2)){
      if(left() < 3000) return;
      const list = await shopifySearch(host, term, Math.min(6000, left()));
      if(list.length) out.searched.shops++;
      const keep = list.filter(function(p){ return matchKind(p.title, '', want) || want.actives.length; }).slice(0, 3);
      await pool(keep, 3, function(p){ return takePage(p.url, null); });
    }
  });
  /* (a) Google Search through Gemini: real product pages (grounding links) + the prices it saw (only used if the page confirms) */
  const googleTask = (async function(){
    if(!opts.grounded) return;
    const sys = 'You find where an agricultural input is sold online in India and at what CURRENT SELLING PRICE. The selling price is the price the buyer pays now — never the MRP or the struck-out "compare at" price. Use Google Search. Never guess a URL or a price.';
    const prompt = 'TASK: PRICE_SEARCH\nPRODUCT: ' + want.q + '\nTECHNICAL: ' + (want.tech || want.actives.map(function(a){ return a.n + (a.pct != null ? ' ' + a.pct + '%' : ''); }).join(' + ') || '-') + '\nKIND: ' + (want.fert ? 'fertilizer' : 'pesticide') + '\n' +
      'Search Indian online shops that sell farm inputs (for example BigHaat, AgroStar, IFFCO Bazar, Katyayani Organics, Kisan Shop, DeHaat, Amazon.in, Flipkart, Moglix, JioMart) for this exact product' + (want.actives.length ? ' and for other brands with exactly the same technical and strength' : '') + '. Skip B2B quote sites (IndiaMART, TradeIndia, Justdial).\n' +
      'Reply ONLY with JSON: {"offers":[{"store":"","url":"<product page URL>","title":"<product title on that page>","pack":"<pack size, e.g. 150 ml>","price":<selling price in rupees, number>,"mrp":<MRP in rupees or 0>,"in_stock":true}]}';
    let g = null; try{ g = await opts.grounded(sys, prompt); }catch(e){ out.note = out.note || (e && e.code === 'no_gemini' ? 'no_gemini' : 'search_failed'); return; }
    if(!g) return;
    out.searched.google = (g.sources || []).length;
    const ai = aiOffersFrom(g.text).filter(function(o){ return !NOT_SHOP.test(hostOf(o.url)); });
    const byHost = {}; ai.forEach(function(o){ (byHost[hostOf(o.url)] = byHost[hostOf(o.url)] || []).push(o); });
    const cands = [];
    (g.sources || []).forEach(function(s){ if(!s || !s.url) return; if(/grounding-api-redirect/.test(s.url) || !NOT_SHOP.test(hostOf(s.url))) cands.push({url: s.url, ai: null}); });
    ai.forEach(function(o){ cands.push({url: o.url, ai: o}); });
    const perHost = {};
    await pool(cands.slice(0, 14), 5, async function(c){
      if(left() < 2000) return;
      let url = c.url;
      if(/grounding-api-redirect/.test(url)){ /* resolve Google's redirect link to the real page first */
        const r = await safeGet(url, {timeout: Math.min(8000, left()), maxBytes: 3000000});
        dbg('google link', url.slice(-40), '→', r.url || '-', r.ok ? 'ok' : (r.error || r.status));
        if(!r.url || NOT_SHOP.test(hostOf(r.url))) return;
        const h = hostOf(r.url), sk = shopKey(r.url); perHost[sk] = (perHost[sk] || 0) + 1; if(perHost[sk] > 3) return;
        const aio = (byHost[h] || []).filter(function(o){ return o.url.split('?')[0] === r.url.split('?')[0]; })[0] || ((byHost[h] || []).length === 1 ? byHost[h][0] : null);
        if(seenUrl.has(r.url)) return; seenUrl.add(r.url);
        const sh = shopifyHandle(r.url);
        if(sh){ const p = await shopifyProduct(sh.origin, sh.handle, Math.min(7000, left())); if(p){ out.searched.pages++; rowsFrom(p, p.url, want, 'shopify').forEach(function(x){ rows.push(x); }); return; } }
        if(!r.ok || !/html|xml/i.test(r.type)) return;
        out.searched.pages++;
        const page = extract(r.text, want, aio);
        const got = rowsFrom(page, r.url, want, page.method); dbg('  page', r.url, page.method || 'no price data', page.offers.length + ' offers', got.length + ' kept');
        got.forEach(function(x){ rows.push(x); });
        return;
      }
      const sk = shopKey(url); perHost[sk] = (perHost[sk] || 0) + 1; if(perHost[sk] > 3) return;
      await takePage(url, c.ai);
    });
  })();
  await Promise.race([Promise.all([shopTask, googleTask]), new Promise(function(r){ setTimeout(r, Math.max(1000, budget - 500)); })]);
  /* one row per shop + pack + price; best value first */
  const seen = new Set(), list = [];
  rows.forEach(function(r){ const k = r.store + '|' + (r.qty || '') + '|' + r.price + '|' + r.match; if(seen.has(k)) return; seen.add(k); list.push(r); });
  const cmp = function(a, b){ if((a.inStock === false) !== (b.inStock === false)) return a.inStock === false ? 1 : -1; if(a.perUnit == null || b.perUnit == null) return a.perUnit == null ? (b.perUnit == null ? a.price - b.price : 1) : -1; return a.perUnit - b.perUnit; };
  const exact = list.filter(function(r){ return r.match === 'exact'; }).sort(cmp).slice(0, 10), same = list.filter(function(r){ return r.match === 'same'; }).sort(cmp).slice(0, 10);
  out.rows = exact.concat(same);
  const ok = function(r){ return r.inStock !== false && r.perUnit != null; };
  out.best = exact.filter(ok)[0] || null; out.bestSame = same.filter(ok)[0] || null;
  return out;
}

module.exports = {findPrices: findPrices, safeGet: safeGet, privateIp: privateIp, urlAllowed: urlAllowed, parsePack: parsePack, extract: extract, matchKind: matchKind, buildWant: buildWant, brandTokens: brandTokens, seenAsPrice: seenAsPrice, shopifyProduct: shopifyProduct, aiOffersFrom: aiOffersFrom, STORES: STORES};
