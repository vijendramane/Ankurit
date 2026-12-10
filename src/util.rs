//! Small shared helpers: JSON answers with the app's security headers, rate limits, who is calling, text clean-up, caches.

use axum::body::Body;
use axum::http::{HeaderMap, HeaderName, HeaderValue, Response, StatusCode};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

pub const SEC_HEADERS: [(&str, &str); 4] = [
    ("x-content-type-options", "nosniff"),
    ("referrer-policy", "strict-origin-when-cross-origin"),
    ("x-frame-options", "SAMEORIGIN"),
    ("permissions-policy", "camera=(self), microphone=(self), geolocation=(self), interest-cohort=()"),
];

pub fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

pub fn add_sec_headers(h: &mut HeaderMap) {
    for (k, v) in SEC_HEADERS {
        h.insert(HeaderName::from_static(k), HeaderValue::from_static(v));
    }
}

/// JSON answer, like sendJSON(res, code, obj, cache) in the Node server.
pub fn json(code: u16, v: &Value, cache: Option<&str>) -> Response<Body> {
    let mut r = Response::new(Body::from(serde_json::to_vec(v).unwrap_or_default()));
    *r.status_mut() = StatusCode::from_u16(code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    let h = r.headers_mut();
    h.insert("content-type", HeaderValue::from_static("application/json; charset=utf-8"));
    h.insert("cache-control", HeaderValue::from_str(cache.unwrap_or("no-store")).unwrap_or(HeaderValue::from_static("no-store")));
    add_sec_headers(h);
    r
}

/// Query string → map (last value wins, like URLSearchParams.get for single values).
pub fn query_map(q: Option<&str>) -> HashMap<String, String> {
    let mut m = HashMap::new();
    if let Some(q) = q {
        for (k, v) in url::form_urlencoded::parse(q.as_bytes()) {
            m.entry(k.into_owned()).or_insert_with(|| v.into_owned());
        }
    }
    m
}
pub fn q<'a>(m: &'a HashMap<String, String>, k: &str) -> &'a str {
    m.get(k).map(|s| s.as_str()).unwrap_or("")
}

pub fn header(h: &HeaderMap, name: &str) -> String {
    h.get(name).and_then(|v| v.to_str().ok()).unwrap_or("").to_string()
}

/// Caller's address: Vercel / proxy headers first, then the socket.
pub fn client_ip(h: &HeaderMap, remote: Option<std::net::SocketAddr>) -> String {
    let v = ["x-vercel-forwarded-for", "x-real-ip", "x-forwarded-for"]
        .iter()
        .map(|n| header(h, n))
        .find(|s| !s.is_empty())
        .unwrap_or_else(|| remote.map(|a| a.ip().to_string()).unwrap_or_default());
    v.split(',').next().unwrap_or("").trim().chars().take(64).collect()
}
/// Anonymous random id the app sends, so phones behind one mobile-network address are counted separately.
pub fn client_id(h: &HeaderMap) -> String {
    header(h, "x-ankurit-client").chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').take(40).collect()
}

/// Only this site (and ALLOWED_ORIGINS) may call the AI / schemes / check endpoints from a browser.
pub fn origin_ok(h: &HeaderMap, allowed: &[String]) -> bool {
    let o = header(h, "origin");
    if o.is_empty() {
        return true;
    }
    let Ok(u) = url::Url::parse(&o) else { return false };
    let host = {
        let x = header(h, "x-forwarded-host");
        if x.is_empty() {
            header(h, "host")
        } else {
            x
        }
    };
    let host = host.split(',').next().unwrap_or("").trim().to_string();
    let uhost = match (u.host_str(), u.port()) {
        (Some(hs), Some(p)) => format!("{}:{}", hs, p),
        (Some(hs), None) => hs.to_string(),
        _ => String::new(),
    };
    if !uhost.is_empty() && uhost == host {
        return true;
    }
    allowed.iter().any(|a| a == o.trim_end_matches('/'))
}

/// Sliding one-minute window per key.
pub struct RateLimiter {
    hits: Mutex<HashMap<String, Vec<u64>>>,
}
impl Default for RateLimiter {
    fn default() -> Self {
        RateLimiter { hits: Mutex::new(HashMap::new()) }
    }
}
impl RateLimiter {
    pub fn ok(&self, ip: &str, bucket: &str, per_min: usize) -> bool {
        let key = format!("{}|{}", bucket, ip);
        let now = now_ms();
        let mut m = self.hits.lock().unwrap();
        if m.len() > 20000 {
            m.retain(|_, v| v.iter().any(|t| now - t < 60000));
        }
        let list = m.entry(key).or_default();
        list.retain(|t| now - t < 60000);
        if list.len() >= per_min {
            return false;
        }
        list.push(now);
        true
    }
    /// Per phone (anonymous id) AND a much higher limit per address — thousands of phones can share one mobile-network address.
    pub fn limit_ok(&self, h: &HeaderMap, remote: Option<std::net::SocketAddr>, bucket: &str, per_phone: usize, per_ip: usize) -> bool {
        let ip = client_ip(h, remote);
        let cid = client_id(h);
        if !self.ok(&ip, &format!("{}:ip", bucket), per_ip) {
            return false;
        }
        let per = if cid.is_empty() { per_phone.max(((per_ip as f64) / 10.0).round() as usize) } else { per_phone };
        self.ok(&format!("{}|{}", ip, if cid.is_empty() { "anon" } else { &cid }), bucket, per)
    }
}

/// Small time-limited memory cache (keeps at most `max` entries; oldest out first).
/// Entries (key → (expiry ms, value)) plus insertion order, so the oldest can be dropped first.
type Lru<V> = (HashMap<String, (u64, V)>, std::collections::VecDeque<String>);

pub struct TtlCache<V: Clone> {
    map: Mutex<Lru<V>>,
    max: usize,
}
impl<V: Clone> TtlCache<V> {
    pub fn new(max: usize) -> Self {
        TtlCache { map: Mutex::new((HashMap::new(), std::collections::VecDeque::new())), max }
    }
    pub fn get(&self, k: &str, ttl_ms: u64) -> Option<V> {
        let m = self.map.lock().unwrap();
        m.0.get(k).and_then(|(at, v)| if now_ms().saturating_sub(*at) < ttl_ms { Some(v.clone()) } else { None })
    }
    /// The value and when it was saved, however old.
    pub fn get_any(&self, k: &str) -> Option<(u64, V)> {
        self.map.lock().unwrap().0.get(k).cloned()
    }
    pub fn set(&self, k: &str, v: V) {
        let mut m = self.map.lock().unwrap();
        if !m.0.contains_key(k) {
            m.1.push_back(k.to_string());
        }
        m.0.insert(k.to_string(), (now_ms(), v));
        while m.0.len() > self.max {
            if let Some(old) = m.1.pop_front() {
                m.0.remove(&old);
            } else {
                break;
            }
        }
    }
    pub fn len(&self) -> usize {
        self.map.lock().unwrap().0.len()
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/* ---------- text (same rules as the JavaScript helpers they replace) ---------- */
/// &#x41; &#65; &amp; &lt; &gt; &quot; &apos; &nbsp; &#39; — three passes, like the old decodeEnt().
pub fn decode_ent(s: &str) -> String {
    use std::sync::LazyLock;
    static HEX: LazyLock<regex::Regex> = LazyLock::new(|| re(r"(?i)&#x([0-9a-f]+);"));
    static DEC: LazyLock<regex::Regex> = LazyLock::new(|| re(r"&#(\d+);"));
    static NAMED: LazyLock<regex::Regex> = LazyLock::new(|| re(r"&(amp|lt|gt|quot|apos|nbsp|#39);"));
    if !s.contains('&') {
        return s.to_string();
    }
    let a = HEX.replace_all(s, |c: &regex::Captures| {
        u32::from_str_radix(&c[1], 16).ok().and_then(char::from_u32).map(|x| x.to_string()).unwrap_or_else(|| c[0].to_string())
    });
    let b = DEC.replace_all(&a, |c: &regex::Captures| {
        c[1].parse::<u32>().ok().and_then(char::from_u32).map(|x| x.to_string()).unwrap_or_else(|| c[0].to_string())
    });
    NAMED
        .replace_all(&b, |c: &regex::Captures| {
            match &c[1] {
                "amp" => "&",
                "lt" => "<",
                "gt" => ">",
                "quot" => "\"",
                "apos" | "#39" => "'",
                _ => " ",
            }
            .to_string()
        })
        .into_owned()
}

pub fn re(p: &str) -> regex::Regex {
    regex::Regex::new(p).expect("bad regex")
}
pub fn fre(p: &str) -> fancy_regex::Regex {
    fancy_regex::Regex::new(p).expect("bad regex")
}

/// Remove scripts, styles and tags; decode entities; squeeze spaces.
pub fn strip_html(s: &str) -> String {
    use std::sync::LazyLock;
    static SCRIPT: LazyLock<regex::Regex> = LazyLock::new(|| re(r"(?is)<script.*?</script>|<style.*?</style>"));
    static TAG: LazyLock<regex::Regex> = LazyLock::new(|| re(r"<[^>]+>"));
    static WS: LazyLock<regex::Regex> = LazyLock::new(|| re(r"\s+"));
    let a = decode_ent(s);
    let b = SCRIPT.replace_all(&a, " ");
    let c = TAG.replace_all(&b, " ");
    let d = decode_ent(&c);
    WS.replace_all(&d, " ").trim().to_string()
}

/// Cut at a word end (if one is in the last 40 %), drop trailing , ; : and spaces, add "…".
pub fn clip(s: &str, n: usize) -> String {
    let s = s.trim();
    if js_len(s) <= n {
        return s.to_string();
    }
    let cut = js_slice(s, n);
    let sp = cut.rfind(' ').map(|i| js_len(&cut[..i]));
    let body = match sp {
        Some(u) if (u as f64) > (n as f64) * 0.6 => {
            let i = cut.rfind(' ').unwrap();
            cut[..i].to_string()
        }
        _ => cut,
    };
    format!("{}…", body.trim_end_matches(|c: char| c == ',' || c == ';' || c == ':' || c.is_whitespace()))
}

pub fn abs_url(u: &str, base: &str) -> String {
    match url::Url::parse(base).and_then(|b| b.join(u.trim())) {
        Ok(x) => x.to_string(),
        Err(_) => match url::Url::parse(u.trim()) {
            Ok(x) => x.to_string(),
            Err(_) => String::new(),
        },
    }
}

/// Today's date in India (YYYY-MM-DD).
pub fn ist_today() -> String {
    ymd(now_ms() + 19_800_000)
}
/// ms since 1970 → YYYY-MM-DD (UTC calendar of that instant).
pub fn ymd(ms: u64) -> String {
    let days = (ms / 86_400_000) as i64;
    let (y, m, d) = civil_from_days(days);
    format!("{:04}-{:02}-{:02}", y, m, d)
}
/// ISO time like JavaScript's toISOString().
pub fn iso(ms: u64) -> String {
    let days = (ms / 86_400_000) as i64;
    let rem = ms % 86_400_000;
    let (y, m, d) = civil_from_days(days);
    format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z", y, m, d, rem / 3_600_000, (rem / 60_000) % 60, (rem / 1000) % 60, rem % 1000)
}
pub fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}
pub fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let mp = if m > 2 { m - 3 } else { m + 9 } as u64;
    let doy = (153 * mp + 2) / 5 + d as u64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe as i64 - 719_468
}

/// JavaScript-like "length" (UTF-16 units) — the app's limits were written that way.
pub fn js_len(s: &str) -> usize {
    s.encode_utf16().count()
}
/// First n UTF-16 units of a string (never splits a character).
pub fn js_slice(s: &str, n: usize) -> String {
    let mut out = String::new();
    let mut used = 0;
    for c in s.chars() {
        let w = c.len_utf16();
        if used + w > n {
            break;
        }
        used += w;
        out.push(c);
    }
    out
}

pub fn s(v: &Value) -> String {
    match v {
        Value::String(x) => x.clone(),
        Value::Null => String::new(),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        _ => String::new(),
    }
}
/// True only for a real positive number: false for 0, negatives and NaN (the JavaScript `x > 0` test).
pub fn is_pos(x: f64) -> bool {
    x > 0.0
}

pub fn gs(v: &Value, k: &str) -> String {
    v.get(k).map(s).unwrap_or_default()
}

/// JavaScript truthiness of a JSON value.
pub fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().map(|f| f != 0.0 && !f.is_nan()).unwrap_or(true),
        Some(Value::String(x)) => !x.is_empty(),
        Some(_) => true,
    }
}

/// Squeeze whitespace and cut (for log lines).
pub fn squeeze(t: &str, n: usize) -> String {
    js_slice(&t.split_whitespace().collect::<Vec<_>>().join(" "), n)
}

/// 128-bit hex digest for cache keys (two SipHash passes with different salts).
pub fn hash_key(s: &str) -> String {
    use std::hash::{Hash, Hasher};
    let mut a = std::collections::hash_map::DefaultHasher::new();
    (0x5eed_u32, s).hash(&mut a);
    let mut b = std::collections::hash_map::DefaultHasher::new();
    (0xa11ce_u32, s).hash(&mut b);
    format!("{:016x}{:016x}", a.finish(), b.finish())
}

/// String(v) as JavaScript writes it (null/undefined → "", arrays joined with ",", objects → "[object Object]").
pub fn js_string(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::String(x) => x.clone(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => js_num_str(n.as_f64().unwrap_or(0.0)),
        Value::Array(l) => l.iter().map(|x| if x.is_null() { String::new() } else { js_string(x) }).collect::<Vec<_>>().join(","),
        Value::Object(_) => "[object Object]".into(),
    }
}
pub fn js_string_opt(v: Option<&Value>) -> String {
    v.map(js_string).unwrap_or_default()
}
/// Number → text the way JavaScript prints it (2 → "2", 2.5 → "2.5").
pub fn js_num_str(f: f64) -> String {
    if f.is_nan() {
        return "NaN".into();
    }
    if f.is_infinite() {
        return if f > 0.0 { "Infinity".into() } else { "-Infinity".into() };
    }
    if f.fract() == 0.0 && f.abs() < 1e21 {
        return format!("{}", f as i64);
    }
    let s = format!("{}", f);
    s
}
/// +v in JavaScript (NaN when it is not a number).
pub fn js_num(v: Option<&Value>) -> f64 {
    match v {
        None => f64::NAN,
        Some(Value::Null) => 0.0,
        Some(Value::Bool(b)) => {
            if *b {
                1.0
            } else {
                0.0
            }
        }
        Some(Value::Number(n)) => n.as_f64().unwrap_or(f64::NAN),
        Some(Value::String(x)) => {
            let t = x.trim();
            if t.is_empty() {
                0.0
            } else if t.chars().all(|c| c.is_ascii_digit() || matches!(c, '.' | 'e' | 'E' | '+' | '-')) {
                t.parse::<f64>().unwrap_or(f64::NAN)
            } else {
                f64::NAN
            }
        }
        Some(Value::Array(l)) => {
            if l.is_empty() {
                0.0
            } else if l.len() == 1 {
                js_num(Some(&Value::String(js_string(&l[0]))))
            } else {
                f64::NAN
            }
        }
        Some(Value::Object(_)) => f64::NAN,
    }
}
/// A JSON number that prints like JavaScript (whole numbers without ".0").
pub fn num(f: f64) -> Value {
    if f.is_finite() && f.fract() == 0.0 && f.abs() < 9.0e15 {
        Value::from(f as i64)
    } else {
        serde_json::Number::from_f64(f).map(Value::Number).unwrap_or(Value::Null)
    }
}

/// encodeURIComponent()
pub fn enc_component(s: &str) -> String {
    use percent_encoding::{utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
    const SET: &AsciiSet =
        &NON_ALPHANUMERIC.remove(b'-').remove(b'_').remove(b'.').remove(b'!').remove(b'~').remove(b'*').remove(b'\'').remove(b'(').remove(b')');
    utf8_percent_encode(s, SET).to_string()
}

/// Standard base64 (with padding).
pub fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for ch in data.chunks(3) {
        let b = [ch[0], *ch.get(1).unwrap_or(&0), *ch.get(2).unwrap_or(&0)];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if ch.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if ch.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}

/// Date.parse() for the formats feeds and APIs use: RFC 2822 ("Tue, 10 Dec 2026 08:00:00 +0530") and ISO 8601.
/// Returns milliseconds since 1970 (UTC). A date-time without a zone is read as UTC.
pub fn parse_date(s: &str) -> Option<i64> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    use std::sync::LazyLock;
    static ISO: LazyLock<regex::Regex> =
        LazyLock::new(|| re(r"^(\d{4})-(\d{2})(?:-(\d{2}))?(?:[T ](\d{2}):(\d{2})(?::(\d{2})(?:[.,](\d+))?)?)?\s*(Z|[+-]\d{2}:?\d{2})?$"));
    static RFC: LazyLock<regex::Regex> = LazyLock::new(|| {
        re(
            r"(?i)^(?:[a-z]{3,9},?\s+)?(\d{1,2})[\s-]+([a-z]{3,9})[\s-]+(\d{2,4})(?:\s+(\d{1,2}):(\d{2})(?::(\d{2}))?)?\s*(gmt|ut|utc|z|est|edt|cst|cdt|mst|mdt|pst|pdt|[+-]\d{4}|[+-]\d{2}:\d{2})?(?:\s*\(.*\))?$",
        )
    });
    let tz = |z: Option<&str>| -> Option<i64> {
        let Some(z) = z else { return Some(0) };
        let zl = z.to_ascii_lowercase();
        Some(match zl.as_str() {
            "z" | "gmt" | "ut" | "utc" => 0,
            "est" => -300,
            "edt" => -240,
            "cst" => -360,
            "cdt" => -300,
            "mst" => -420,
            "mdt" => -360,
            "pst" => -480,
            "pdt" => -420,
            _ => {
                let sign = if zl.starts_with('-') { -1 } else { 1 };
                let d: String = zl.chars().filter(|c| c.is_ascii_digit()).collect();
                if d.len() != 4 {
                    return None;
                }
                sign * (d[..2].parse::<i64>().ok()? * 60 + d[2..].parse::<i64>().ok()?)
            }
        })
    };
    let build = |y: i64, mo: u32, d: u32, h: i64, mi: i64, se: i64, ms: i64, off_min: i64| -> Option<i64> {
        if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 24 || mi > 59 || se > 60 {
            return None;
        }
        Some(days_from_civil(y, mo, d) * 86_400_000 + ((h * 60 + mi) * 60 + se) * 1000 + ms - off_min * 60_000)
    };
    if let Some(c) = ISO.captures(s) {
        let g = |i: usize| c.get(i).map(|m| m.as_str());
        let ms = g(7)
            .map(|f| {
                let f3: String = f.chars().chain("000".chars()).take(3).collect();
                f3.parse::<i64>().unwrap_or(0)
            })
            .unwrap_or(0);
        return build(
            g(1)?.parse().ok()?,
            g(2)?.parse().ok()?,
            g(3).unwrap_or("1").parse().ok()?,
            g(4).unwrap_or("0").parse().ok()?,
            g(5).unwrap_or("0").parse().ok()?,
            g(6).unwrap_or("0").parse().ok()?,
            ms,
            tz(g(8))?,
        );
    }
    if let Some(c) = RFC.captures(s) {
        let g = |i: usize| c.get(i).map(|m| m.as_str());
        let mon = g(2)?.to_ascii_lowercase();
        let mo =
            ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"].iter().position(|m| mon.starts_with(m))? as u32 + 1;
        let mut y: i64 = g(3)?.parse().ok()?;
        if y < 50 {
            y += 2000
        } else if y < 100 {
            y += 1900
        }
        return build(
            y,
            mo,
            g(1)?.parse().ok()?,
            g(4).unwrap_or("0").parse().ok()?,
            g(5).unwrap_or("0").parse().ok()?,
            g(6).unwrap_or("0").parse().ok()?,
            0,
            tz(g(7))?,
        );
    }
    None
}

/// parseFloat(): the number at the start of the text (NaN when there is none).
pub fn parse_float(s: &str) -> f64 {
    use std::sync::LazyLock;
    static R: LazyLock<regex::Regex> = LazyLock::new(|| re(r"^[+-]?(?:Infinity|\d+\.?\d*(?:[eE][+-]?\d+)?|\.\d+(?:[eE][+-]?\d+)?)"));
    let t = s.trim_start();
    match R.find(t) {
        Some(m) => {
            let x = m.as_str();
            if x.ends_with("Infinity") {
                if x.starts_with('-') {
                    f64::NEG_INFINITY
                } else {
                    f64::INFINITY
                }
            } else {
                x.parse().unwrap_or(f64::NAN)
            }
        }
        None => f64::NAN,
    }
}
/// Math.round()
pub fn js_round(x: f64) -> f64 {
    (x + 0.5).floor()
}
/// Number.prototype.toFixed()
pub fn to_fixed(x: f64, d: usize) -> String {
    format!("{:.*}", d, x)
}
