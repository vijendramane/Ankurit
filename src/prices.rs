//! Online SELLING prices (never MRP) of a pesticide / fertiliser, verified on each shop's own product page.
//!
//! 1. Candidate product pages come from (a) Google Search through Gemini and (b) the search of agri shops that run on Shopify.
//! 2. Each page is fetched with the safe fetcher: https only, public internet addresses only, size and time limits.
//! 3. The selling price is read from the page's own structured data (Shopify variant price, schema.org offers, og:price meta…).
//!    A price the search found is accepted only if the page itself shows it next to ₹ and not as MRP / struck-out price.
//! 4. The page must be about this product (brand in the title) or the same technical with the same strength.
//! 5. Pack size is read from the variant / title to give the price per litre / kg.
//!
//! Anything that cannot be verified is dropped — a wrong price is worse than no price.

use crate::agri::{self, Found};
use crate::jsre::JsRe;
use crate::util::{self, js_len, js_round, js_slice, js_string, js_string_opt};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

const UA: &str = "Mozilla/5.0 (compatible; AnkuritPriceCheck/1.0; +https://github.com/vijendramane/Ankurit)";
const DEFAULT_STORES: &str = "www.bighaat.com,katyayaniorganics.com,krishisevakendra.in,agriplexindia.com";

/// tests only: "localhost:4100" lets the test shop server on this machine through. Never set this on a real server.
static TEST_ALLOW: LazyLock<Vec<String>> = LazyLock::new(|| {
    std::env::var("PRICE_TEST_ALLOW").unwrap_or_default().split(',').map(|s| s.trim().to_lowercase()).filter(|s| !s.is_empty()).collect()
});
static TEST_HOSTS: LazyLock<Vec<String>> = LazyLock::new(|| TEST_ALLOW.iter().map(|s| s.split(':').next().unwrap_or("").to_string()).collect());
pub static STORES: LazyLock<Vec<String>> = LazyLock::new(|| {
    let v = std::env::var("PRICE_STORES").unwrap_or_else(|_| DEFAULT_STORES.to_string());
    static SCHEME: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"^https?://"));
    static PATH: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"/.*$"));
    v.split(',').map(|s| PATH.replace(&SCHEME.replace(&s.trim().to_lowercase(), ""), "").into_owned()).filter(|s| !s.is_empty()).collect()
});
static DEBUG: LazyLock<bool> = LazyLock::new(|| matches!(std::env::var("PRICE_DEBUG").unwrap_or_default().to_lowercase().as_str(), "1" | "true"));
macro_rules! dbg_p { ($($t:tt)*) => { if *DEBUG { eprintln!("[prices] {}", format!($($t)*)); } } }

/// Not shops: B2B "get latest price" quotes, news, video, government, encyclopaedias.
static NOT_SHOP: LazyLock<JsRe> = LazyLock::new(|| {
    JsRe::i(
        r"(^|\.)(indiamart\.com|tradeindia\.com|exportersindia\.com|justdial\.com|alibaba\.com|made-in-china\.com|dial4trade\.com|sulekha\.com|olx\.in|quikr\.com|youtube\.com|youtu\.be|facebook\.com|instagram\.com|twitter\.com|x\.com|wikipedia\.org|wikimedia\.org|researchgate\.net|scribd\.com|quora\.com|reddit\.com|pinterest\.com|linkedin\.com|blogspot\.com|wordpress\.com|medium\.com|krishijagran\.com|agrowon\.com|gov\.in|nic\.in|icar\.org\.in|ac\.in|edu|google\.com|vertexaisearch\.cloud\.google\.com)$",
    )
});

/* ---------- safe fetch ---------- */
fn v4private(o: [u8; 4]) -> bool {
    let (a, b) = (o[0], o[1]);
    a == 0
        || a == 10
        || a == 127
        || (a == 100 && (64..=127).contains(&b))
        || (a == 169 && b == 254)
        || (a == 172 && (16..=31).contains(&b))
        || (a == 192 && (b == 168 || b == 0))
        || (a == 198 && (b == 18 || b == 19 || b == 51))
        || (a == 203 && b == 0)
        || a >= 224
}
/// Private, local, reserved or special-use address (never fetched).
pub fn private_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => v4private(v.octets()),
        IpAddr::V6(v) => {
            let seg = v.segments();
            if let Some(m) = v.to_ipv4_mapped() {
                return v4private(m.octets());
            }
            if seg[0] == 0x64 && seg[1] == 0xff9b && seg[2..6].iter().all(|x| *x == 0) {
                let o = v.octets();
                return v4private([o[12], o[13], o[14], o[15]]);
            }
            v.is_unspecified()
                || v.is_loopback()
                || (seg[0] & 0xfe00) == 0xfc00
                || (seg[0] & 0xffc0) == 0xfe80
                || (seg[0] & 0xff00) == 0xff00
                || (seg[0] == 0x2001 && seg[1] == 0x0db8)
                || seg[0] == 0x2002
                || (seg[0] == 0x2001 && seg[1] == 0)
                || (seg[0] == 0x0100 && seg[1..4].iter().all(|x| *x == 0))
                || seg[0] == 0
                || (seg[0] & 0xffc0) == 0xfec0
        }
    }
}
fn test_host(h: &str) -> bool {
    TEST_HOSTS.iter().any(|x| x == &h.to_lowercase())
}
fn host_port(x: &url::Url) -> String {
    match (x.host_str(), x.port()) {
        (Some(h), Some(p)) => format!("{}:{}", h, p),
        (Some(h), None) => h.to_string(),
        _ => String::new(),
    }
}
pub fn url_allowed(x: &url::Url) -> bool {
    if TEST_ALLOW.iter().any(|t| *t == host_port(x).to_lowercase()) {
        return true;
    }
    if x.scheme() != "https" || x.port().is_some() || !x.username().is_empty() || x.password().is_some() {
        return false;
    }
    match x.host() {
        Some(url::Host::Domain(h)) => {
            static LOCAL: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"(^|\.)(localhost|local|internal|lan|home|corp|intranet)$"));
            let h = h.to_lowercase();
            h.contains('.') && !LOCAL.is_match(&h)
        }
        _ => false,
    }
}

#[derive(Debug)]
struct Blocked;
impl std::fmt::Display for Blocked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("blocked address")
    }
}
impl std::error::Error for Blocked {}

/// DNS that refuses names pointing at private / local addresses (so a shop page cannot make the server fetch the inside network).
struct SafeResolver;
impl reqwest::dns::Resolve for SafeResolver {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let host = name.as_str().to_string();
        Box::pin(async move {
            let list: Vec<SocketAddr> =
                tokio::net::lookup_host((host.as_str(), 0)).await.map_err(|e| Box::new(e) as Box<dyn std::error::Error + Send + Sync>)?.collect();
            if list.is_empty() {
                return Err("no address".into());
            }
            if !test_host(&host) && list.iter().any(|a| private_ip(a.ip())) {
                return Err(Box::new(Blocked) as Box<dyn std::error::Error + Send + Sync>);
            }
            Ok(Box::new(list.into_iter()) as reqwest::dns::Addrs)
        })
    }
}
pub fn safe_client() -> reqwest::Client {
    reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .dns_resolver(Arc::new(SafeResolver))
        .connect_timeout(Duration::from_secs(6))
        .pool_max_idle_per_host(2)
        .build()
        .expect("safe http client")
}
fn is_blocked(e: &reqwest::Error) -> bool {
    let mut src: Option<&(dyn std::error::Error + 'static)> = std::error::Error::source(e);
    while let Some(s) = src {
        if s.downcast_ref::<Blocked>().is_some() || s.to_string().contains("blocked address") {
            return true;
        }
        src = s.source();
    }
    false
}

#[derive(Clone, Debug, Default)]
pub struct Got {
    pub ok: bool,
    pub status: u16,
    pub url: String,
    pub ctype: String,
    pub text: String,
    pub error: String,
    pub truncated: bool,
}
fn fail(error: &str, url: &str) -> Got {
    Got { error: error.into(), url: url.into(), ..Default::default() }
}

/// GET a public page. Never fails: errors come back in `error`.
pub async fn safe_get(url: &str, timeout_ms: u64, max_bytes: usize, accept: Option<&str>) -> Got {
    let client = &crate::app().net.safe;
    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    let mut hops = 0;
    let mut cur = url.to_string();
    loop {
        let Ok(x) = url::Url::parse(&cur) else { return fail("bad_url", "") };
        if !url_allowed(&x) {
            return fail("blocked_url", x.as_str());
        }
        let left = deadline.saturating_duration_since(Instant::now());
        if left < Duration::from_millis(50) {
            return fail("timeout", x.as_str());
        }
        let rq = client
            .get(x.clone())
            .timeout(left)
            .header("user-agent", UA)
            .header("accept", accept.unwrap_or("text/html,application/xhtml+xml,application/json;q=0.9,*/*;q=0.5"))
            .header("accept-language", "en-IN,en;q=0.9,hi;q=0.6");
        let mut resp = match rq.send().await {
            Ok(r) => r,
            Err(e) => {
                return fail(
                    if is_blocked(&e) {
                        "blocked_address"
                    } else if e.is_timeout() {
                        "timeout"
                    } else {
                        "network"
                    },
                    x.as_str(),
                )
            }
        };
        let st = resp.status().as_u16();
        if (300..400).contains(&st) {
            if let Some(loc) = resp.headers().get("location").and_then(|l| l.to_str().ok()) {
                hops += 1;
                if hops > 4 {
                    return fail("redirects", x.as_str());
                }
                match x.join(loc) {
                    Ok(n) => {
                        cur = n.to_string();
                        continue;
                    }
                    Err(_) => return fail("bad_redirect", ""),
                }
            }
        }
        let ctype = resp.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
        let mut buf: Vec<u8> = Vec::new();
        let mut cut = false;
        loop {
            match resp.chunk().await {
                Ok(Some(c)) => {
                    buf.extend_from_slice(&c);
                    if buf.len() >= max_bytes {
                        cut = true;
                        break;
                    }
                }
                Ok(None) => break,
                Err(e) => {
                    if e.is_timeout() {
                        return fail("timeout", x.as_str());
                    }
                    if buf.is_empty() {
                        return fail("decode", x.as_str());
                    }
                    break;
                }
            }
        }
        return Got {
            ok: (200..300).contains(&st),
            status: st,
            url: x.to_string(),
            ctype,
            text: String::from_utf8_lossy(&buf).into_owned(),
            error: String::new(),
            truncated: cut,
        };
    }
}

/* ---------- small parsers ---------- */
/// A price from page data: 445, "445.00", "₹ 1,250", {amount: …}. NaN when it is not a plain number.
pub fn num(v: Option<&Value>) -> f64 {
    static CLEAN: LazyLock<JsRe> = LazyLock::new(|| JsRe::i(r"[₹,\s]|rs\.?|inr"));
    static PLAIN: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"^[0-9]+(\.[0-9]+)?$"));
    let mut v = v.cloned().unwrap_or(Value::Null);
    if v.is_object() || v.is_array() {
        let pick = |k: &str| v.get(k).filter(|x| !x.is_null()).cloned();
        v = pick("amount").or_else(|| pick("value")).or_else(|| pick("price")).unwrap_or(Value::Null);
    }
    if let Value::Number(n) = &v {
        return n.as_f64().filter(|f| f.is_finite()).unwrap_or(f64::NAN);
    }
    let s = CLEAN.replace_all(&js_string(&v), "").into_owned();
    if PLAIN.is_match(&s) {
        s.parse().unwrap_or(f64::NAN)
    } else {
        f64::NAN
    }
}
fn numv(v: &Value) -> f64 {
    num(Some(v))
}
fn num_str(s: &str) -> f64 {
    num(Some(&Value::String(s.to_string())))
}

/// The page's own entity decoding (one pass per entity, in this order).
pub fn decode(s: &str) -> String {
    static NUMDEC: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"&#(\d+);"));
    static NUMHEX: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"(?i)&#x([0-9a-f]+);"));
    static APOS: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"&#0?39;|&apos;"));
    if !s.contains('&') {
        return s.to_string();
    }
    let unit = |n: u64| -> String { char::from_u32((n & 0xFFFF) as u32).map(|c| c.to_string()).unwrap_or_else(|| "\u{FFFD}".into()) };
    let a = s.replace("&amp;", "&").replace("&quot;", "\"");
    let a = APOS.replace_all(&a, "'").replace("&lt;", "<").replace("&gt;", ">").replace("&nbsp;", " ");
    let a = NUMDEC.replace_all(&a, |c: &regex::Captures| unit(c[1].parse::<u64>().unwrap_or(0xFFFD)));
    NUMHEX.replace_all(&a, |c: &regex::Captures| unit(u64::from_str_radix(&c[1], 16).unwrap_or(0xFFFD))).into_owned()
}
pub fn strip(html: &str) -> String {
    static SCRIPT: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"(?i)<script[\s\S]*?</script>|<style[\s\S]*?</style>"));
    static TAG: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"<[^>]+>"));
    static WS: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"\s+"));
    let a = SCRIPT.replace_all(html, " ");
    let b = TAG.replace_all(&a, " ");
    WS.replace_all(&decode(&b), " ").trim().to_string()
}
static ATTR_RE: LazyLock<Mutex<HashMap<String, Arc<regex::Regex>>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
fn attr(tag: &str, name: &str) -> Option<String> {
    let r = ATTR_RE
        .lock()
        .unwrap()
        .entry(name.to_string())
        .or_insert_with(|| Arc::new(util::re(&format!(r#"(?i)\s{}\s*=\s*("([^"]*)"|'([^']*)'|([^\s>]+))"#, regex::escape(name)))))
        .clone();
    r.captures(tag).map(|c| decode(c.get(2).or(c.get(3)).or(c.get(4)).map(|m| m.as_str()).unwrap_or("")))
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pack {
    pub qty: f64,
    pub unit: &'static str,
    pub label: String,
}
fn fmt_qty(q: f64, unit: &str) -> String {
    if q >= 1000.0 {
        format!("{}{}", util::js_num_str(js_round(q / 10.0) / 100.0), if unit == "ml" { " L" } else { " kg" })
    } else {
        format!("{}{}", util::js_num_str(js_round(q * 10.0) / 10.0), if unit == "ml" { " ml" } else { " g" })
    }
}
/// "150 ml", "1 ltr", "500 gms", "30 ml × 5", "Coragen 60ml (Pack of 8)", "45 kg bag" → quantity in ml or g.
pub fn parse_pack(text: &str) -> Option<Pack> {
    static THOUS: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"([0-9]),([0-9]{3})"));
    static PACK: LazyLock<JsRe> = LazyLock::new(|| {
        JsRe::cs(
            r"(\d+(?:\.\d+)?)\s*(ml|millilit(?:re|er)s?|l|lit(?:re|er)s?|ltrs?|lt|g|gm|gms|grams?|gram|kgs?|kilo(?:gram)?s?)(?![a-z])(?:\s*(?:x|×|\*)\s*(\d{1,3})(?!\d)(?!\s*(?:ml|l\b|g\b|kg|gm|ltr|lit)))?",
        )
    });
    static PACKOF: LazyLock<JsRe> = LazyLock::new(|| JsRe::cs(r"pack\s*of\s*(\d{1,3})(?!\d)(?!\s*(?:ml|l\b|g\b|kg|gm|ltr|lit))"));
    static LIQ: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"^(ml|milli|l|lit|ltr|lt)"));
    static LIT: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"^(l|lit|ltr|lt)"));
    static KG: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"^(kg|kilo)"));
    let s = THOUS.replace_all(&text.to_lowercase(), "${1}${2}").into_owned();
    let c = PACK.captures(&s)?;
    let (start, _, _) = c[0].unwrap();
    let mut q: f64 = c[1].unwrap().2.parse().ok()?;
    let u = c[2].unwrap().2;
    let liquid = LIQ.is_match(u) || u == "l";
    if LIT.is_match(u) && !u.starts_with("milli") {
        q *= 1000.0;
    }
    if KG.is_match(u) {
        q *= 1000.0;
    }
    let mut mult: f64 = c.get(3).copied().flatten().and_then(|m| m.2.parse::<f64>().ok()).unwrap_or(1.0);
    if mult == 1.0 {
        if let Some(p) = PACKOF.group(&s[start..], 1) {
            let m: f64 = p.parse().unwrap_or(0.0);
            mult = if m > 0.0 { m } else { 1.0 };
        }
    }
    q *= mult;
    if !util::is_pos(q) || q > 5e6 {
        return None;
    }
    let unit = if liquid { "ml" } else { "g" };
    Some(Pack { qty: js_round(q * 100.0) / 100.0, unit, label: fmt_qty(q, unit) })
}

/* ---------- what are we looking for ---------- */
static STOP: LazyLock<JsRe> = LazyLock::new(|| {
    JsRe::i(
        r"^(insecticides?|fungicides?|herbicides?|weedicides?|pesticides?|acaricides?|miticides?|nematicides?|bactericides?|fertili[sz]ers?|plant|growth|regulators?|liquid|powder|granules?|granular|bottle|bag|pack|packet|ml|ltr|litre|liter|lit|kg|kgs|gm|gms|grams?|sc|ec|wp|wg|wdg|sg|sl|od|zc|cs|gr|cg|ew|me|fs|ds|the|and|of|for|with|new|original|genuine|buy|online|price|best|fmc|bayer|syngenta|upl|basf|corteva|dhanuka|rallis|tata|godrej|iffco|coromandel|crystal|sumitomo|adama|nichino|insecticide|india|ltd|limited|pvt|agro|agri|agritech|chemicals?|crop|science|sciences|care|organics?|technical|tech|w\/w|w\/v|ww|wv|neem|coated|bags?)$",
    )
});
pub fn brand_tokens(name: &str) -> Vec<String> {
    static NONW: LazyLock<JsRe> = LazyLock::new(|| JsRe::cs(r"[^a-z0-9\u0900-\u097f ]+"));
    static CHEM: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"^(chlorantranil|emamect|imidaclo|thiameth|mancoz|carbend|copper|sulphur)"));
    NONW.replace_all(&agri::norm(name), " ")
        .split(' ')
        .filter(|w| {
            js_len(w) >= 3
                && !STOP.is_match(w)
                && !w.starts_with(|c: char| c.is_ascii_digit())
                && agri::detect_actives(w).is_empty()
                && !CHEM.is_match(w)
        })
        .take(4)
        .map(|w| w.to_string())
        .collect()
}
pub fn grade_of(text: &str) -> String {
    static G: LazyLock<JsRe> = LazyLock::new(|| JsRe::cs(r"\b(\d{1,2})\s*[:\-]\s*(\d{1,2})\s*[:\-]\s*(\d{1,2})(?:\s*[:\-]\s*(\d{1,2}))?\b"));
    let Some(c) = G.captures(text) else { return String::new() };
    (1..=4).filter_map(|i| c.get(i).copied().flatten()).map(|m| m.2.parse::<u32>().unwrap_or(0).to_string()).collect::<Vec<_>>().join("-")
}

#[derive(Clone, Debug)]
pub struct Want {
    pub q: String,
    pub tech: String,
    pub tokens: Vec<String>,
    pub actives: Vec<(String, Option<f64>)>,
    pub fert: bool,
    pub grade: String,
}
pub fn build_want(q: &str, tech: &str, kind: &str) -> Want {
    static UREA: LazyLock<JsRe> = LazyLock::new(|| JsRe::i(r"\burea\b"));
    static DAP: LazyLock<JsRe> = LazyLock::new(|| JsRe::i(r"\bdap\b|di[\s-]*ammonium"));
    static FERTW: LazyLock<regex::Regex> = LazyLock::new(|| {
        util::re(
            r"^(urea|dap|mop|ssp|npk|potash|muriate|single|super|phosphate|sulphate|sulfate|nitrate|zinc|magnesium|calcium|boron|ammonium|water|soluble)$",
        )
    });
    let ta = agri::detect_actives(tech);
    let actives: Vec<Found> = if !ta.is_empty() { ta } else { agri::detect_actives(q) };
    let fert = kind == "fertilizer" || (actives.is_empty() && agri::looks_fertilizer(&format!("{} {}", q, tech)));
    let q_tokens = brand_tokens(q);
    let tokens: Vec<String> = if fert { q_tokens.into_iter().filter(|w| !FERTW.is_match(w)).collect() } else { q_tokens };
    let both = format!("{} {}", q, tech);
    let mut grade = grade_of(q);
    if grade.is_empty() {
        grade = grade_of(tech);
    }
    if grade.is_empty() {
        grade = if UREA.is_match(&both) {
            "urea".into()
        } else if DAP.is_match(&both) {
            "18-46-0".into()
        } else {
            String::new()
        };
    }
    Want {
        q: q.into(),
        tech: tech.into(),
        tokens,
        actives: actives.iter().map(|a| (a.n.clone(), a.pct)).collect(),
        fert,
        grade: if fert { grade } else { String::new() },
    }
}
fn tech_snippet(desc: &str) -> String {
    static T: LazyLock<JsRe> = LazyLock::new(|| {
        JsRe::i(
            r"(technical\s*(?:name|content|composition)?|composition|active\s*ingredients?|chemical\s*(?:name|composition)|technical)\s*[:\-–]?\s*([^\n|]{3,140})",
        )
    });
    match T.group(desc, 2) {
        Some(m) => m.to_string(),
        None => js_slice(desc, 400),
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Exact,
    Same,
}
/// Exact = this product (brand in the product title); Same = same technical(s) and strength, other brand; None = not it.
pub fn match_kind(name: &str, desc: &str, want: &Want) -> Option<Kind> {
    static UREA: LazyLock<JsRe> = LazyLock::new(|| JsRe::cs(r"\burea\b"));
    static NOTUREA: LazyLock<JsRe> = LazyLock::new(|| JsRe::cs(r"phosphate|nano|liquid|17\s*[-:]\s*44"));
    let nm = agri::norm(name);
    let brand = !want.tokens.is_empty() && want.tokens.iter().all(|w| nm.contains(w.as_str()));
    if want.fert {
        let mut g = grade_of(name);
        if g.is_empty() && UREA.is_match(&nm) && !NOTUREA.is_match(&nm) {
            g = "urea".into();
        }
        if !want.grade.is_empty() && g == want.grade {
            return Some(if brand || want.tokens.is_empty() { Kind::Exact } else { Kind::Same });
        }
        if want.grade.is_empty() && brand {
            return Some(Kind::Exact);
        }
        return None;
    }
    let page = agri::detect_actives(&format!("{} {}", name, tech_snippet(desc)));
    let wants = |n: &str| want.actives.iter().any(|(a, _)| a == n);
    let strength_clash = want
        .actives
        .iter()
        .any(|(n, pct)| pct.map(|p| page.iter().any(|x| &x.n == n && x.pct.map(|q| (q - p).abs() > 0.05).unwrap_or(false))).unwrap_or(false));
    let other = page.iter().filter(|p| !wants(&p.n)).count();
    if brand && !strength_clash && !(!want.actives.is_empty() && other > 0 && !page.iter().any(|p| wants(&p.n))) {
        return Some(Kind::Exact);
    }
    if want.actives.is_empty() || strength_clash || other > 0 {
        return None;
    }
    let all = want.actives.iter().all(|(n, pct)| {
        page.iter().any(|p| {
            &p.n == n
                && match pct {
                    None => true,
                    Some(a) => p.pct.map(|q| (q - a).abs() <= 0.05).unwrap_or(false),
                }
        })
    });
    if all {
        Some(Kind::Same)
    } else {
        None
    }
}

/* ---------- reading prices from a page ---------- */
#[derive(Clone, Debug)]
pub struct Offer {
    pub name: String,
    pub prod: Option<String>,
    pub variant_title: String,
    pub price: f64,
    pub mrp: f64,
    pub avail: Option<bool>,
    aggregate: bool,
}
impl Offer {
    fn new(name: String, prod: Option<String>, price: f64, mrp: f64, avail: Option<bool>) -> Offer {
        Offer { name, prod, variant_title: String::new(), price, mrp, avail, aggregate: false }
    }
}
#[derive(Clone, Debug, Default)]
pub struct Page {
    pub name: String,
    pub desc: String,
    pub method: String,
    pub offers: Vec<Offer>,
    pub url: String,
}

fn ld_blocks(html: &str) -> Vec<Value> {
    static R: LazyLock<regex::Regex> =
        LazyLock::new(|| util::re(r#"(?i)<script[^>]*type\s*=\s*["']?application/ld\+json["']?[^>]*>([\s\S]*?)</script>"#));
    static CTRL: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"[\x00-\x1f]+"));
    R.captures_iter(html).filter_map(|c| serde_json::from_str(&CTRL.replace_all(c[1].trim(), " ")).ok()).collect()
}
fn walk<'a>(o: &'a Value, d: usize, f: &mut dyn FnMut(&'a Value)) {
    if d > 9 {
        return;
    }
    match o {
        Value::Array(l) => {
            for x in l {
                walk(x, d + 1, f);
            }
        }
        Value::Object(m) => {
            f(o);
            for (_, v) in m {
                if v.is_object() || v.is_array() {
                    walk(v, d + 1, f);
                }
            }
        }
        _ => {}
    }
}
fn type_is(o: &Value, t: &str) -> bool {
    match o.get("@type") {
        Some(Value::String(s)) => s == t,
        Some(Value::Array(l)) => l.iter().any(|x| x == t),
        _ => false,
    }
}
fn avail_of(v: Option<&Value>) -> Option<bool> {
    static OUT: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"(?i)outofstock|soldout|discontinued"));
    let s = v.filter(|x| util::truthy(Some(x))).map(js_string).unwrap_or_default();
    if s.is_empty() {
        None
    } else {
        Some(!OUT.is_match(&s))
    }
}
fn obj_truthy(v: &Value) -> bool {
    v.is_object() || v.is_array()
}

/// Offers from schema.org data.
fn ld_offers(blocks: &[Value]) -> (String, String, Vec<Offer>) {
    static CUR: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"(?i)inr|₹|rs"));
    static LIST: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"(?i)ListPrice|StrikethroughPrice|MSRP"));
    static SALE: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"(?i)SalePrice"));
    let mut prods: Vec<&Value> = Vec::new();
    for b in blocks {
        walk(b, 0, &mut |o| {
            if type_is(o, "Product") || type_is(o, "ProductGroup") {
                prods.push(o);
            }
        });
    }
    let mut out: Vec<Offer> = Vec::new();
    let mut pname = String::new();
    let mut pdesc = String::new();
    for p in prods {
        let nm = decode(&p.get("name").filter(|x| util::truthy(Some(x))).map(js_string).unwrap_or_default());
        if !nm.is_empty() && pname.is_empty() {
            pname = nm.clone();
        }
        if util::truthy(p.get("description")) && pdesc.is_empty() {
            pdesc = decode(&js_string_opt(p.get("description")));
        }
        let Some(offers) = p.get("offers").filter(|x| util::truthy(Some(x))) else { continue };
        let offers: Vec<&Value> = match offers {
            Value::Array(l) => l.iter().collect(),
            x => vec![x],
        };
        for of in offers {
            if !obj_truthy(of) {
                continue;
            }
            if util::truthy(of.get("priceCurrency")) && !CUR.is_match(&js_string_opt(of.get("priceCurrency"))) {
                continue;
            }
            let mut price = num(of.get("price"));
            let mut mrp = f64::NAN;
            let specs: Vec<Value> = match of.get("priceSpecification") {
                Some(Value::Array(l)) => l.clone(),
                Some(x) if util::truthy(Some(x)) => vec![x.clone()],
                _ => vec![],
            };
            for sp in &specs {
                if !obj_truthy(sp) {
                    continue;
                }
                let tp = sp.get("priceType").filter(|x| util::truthy(Some(x))).map(js_string).unwrap_or_default();
                let v = num(sp.get("price"));
                if LIST.is_match(&tp) {
                    mrp = v;
                } else if SALE.is_match(&tp) || (tp.is_empty() && price.is_nan()) {
                    price = v;
                }
            }
            if price.is_nan() && type_is(of, "AggregateOffer") {
                let lp = num(of.get("lowPrice"));
                if !util::is_pos(lp) {
                    continue;
                }
                let mut o = Offer::new(nm.clone(), Some(nm.clone()), lp, f64::NAN, avail_of(of.get("availability")));
                o.aggregate = true;
                out.push(o);
                continue;
            }
            if !util::is_pos(price) {
                continue;
            }
            let on = decode(&of.get("name").filter(|x| util::truthy(Some(x))).map(js_string).unwrap_or_default());
            let name = if !on.is_empty() && on != nm {
                if on.to_lowercase().contains(&nm.to_lowercase()) {
                    on
                } else {
                    format!("{} {}", nm, on)
                }
            } else {
                nm.clone()
            };
            out.push(Offer::new(name, Some(nm.clone()), price, mrp, avail_of(of.get("availability"))));
        }
    }
    let real: Vec<Offer> = out.iter().filter(|x| !x.aggregate).cloned().collect();
    (pname, pdesc, if real.is_empty() { out } else { real })
}
fn meta_map(html: &str) -> HashMap<String, String> {
    static R: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"(?i)<meta\b[^>]*>"));
    let mut m = HashMap::new();
    for t in R.find_iter(html) {
        let t = t.as_str();
        let k = [attr(t, "property"), attr(t, "name"), attr(t, "itemprop")]
            .into_iter()
            .flatten()
            .find(|x| !x.is_empty())
            .unwrap_or_default()
            .to_lowercase();
        if let Some(v) = attr(t, "content") {
            if !k.is_empty() && !m.contains_key(&k) {
                m.insert(k, v);
            }
        }
    }
    m
}
fn micro_offers(html: &str) -> (Vec<f64>, String) {
    static TAG: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r#"(?i)<[a-z]+(?-u:\b)[^>]*itemprop\s*=\s*["']price["'][^>]*>"#));
    static AFTER: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"^\s*([₹0-9.,\s]+)<"));
    static NAME: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r#"(?i)<[a-z]+(?-u:\b)[^>]*itemprop\s*=\s*["']name["'][^>]*>([^<]{3,200})<"#));
    let mut out = Vec::new();
    for t in TAG.find_iter(html) {
        let v = match attr(t.as_str(), "content") {
            Some(v) => Some(v),
            None => {
                let after = js_slice(&html[t.end()..], 40);
                AFTER.captures(&after).map(|c| c[1].to_string())
            }
        };
        let p = v.map(|v| num_str(&v)).unwrap_or(f64::NAN);
        if p > 0.0 {
            out.push(p);
        }
    }
    let nm = NAME.captures(html).map(|c| decode(&c[1]).trim().to_string()).unwrap_or_default();
    (out, nm)
}
static SELLK: LazyLock<regex::Regex> = LazyLock::new(|| {
    util::re(r"(?i)^(?:selling_?price|sale_?price|special_?price|offer_?price|discounted_?price|final_?price|effective_?price|our_?price|price)$")
});
static MRPK: LazyLock<regex::Regex> = LazyLock::new(|| {
    util::re(
        r"(?i)^(?:mrp|max_?retail_?price|compare_?at_?price|list_?price|original_?price|regular_?price|strike_?price|old_?price|was_?price|actual_?price)$",
    )
});
fn first_truthy<'a>(o: &'a Value, keys: &[&str]) -> Option<&'a Value> {
    keys.iter().filter_map(|k| o.get(*k)).find(|v| util::truthy(Some(v)))
}

/// Next.js / headless shop data: find the product object (its title matches) and its variants.
fn next_offers(html: &str, want: &Want) -> Option<Page> {
    static R: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r#"(?i)<script[^>]*id\s*=\s*["']__NEXT_DATA__["'][^>]*>([\s\S]*?)</script>"#));
    let m = R.captures(html)?;
    let j: Value = serde_json::from_str(&m[1]).ok()?;
    let mut best: Option<Page> = None;
    walk(&j, 0, &mut |o| {
        if best.is_some() {
            return;
        }
        let Some(Value::String(title)) = first_truthy(o, &["title", "name", "productName", "product_name"]) else { return };
        if js_len(title) < 3 {
            return;
        }
        let kids = first_truthy(o, &["variants", "skus", "packs", "sizes", "variantList", "product_variants"]);
        let mut list: Vec<&Value> = match kids {
            Some(Value::Array(l)) => l.iter().collect(),
            Some(k) => match (k.get("nodes"), k.get("edges")) {
                (Some(Value::Array(n)), _) => n.iter().collect(),
                (_, Some(Value::Array(e))) => e.iter().map(|x| x.get("node").unwrap_or(&Value::Null)).collect(),
                _ => vec![],
            },
            None => vec![],
        };
        list.push(o);
        let mut rows: Vec<Offer> = Vec::new();
        for v in list {
            let Some(vm) = v.as_object() else { continue };
            let mut sell = f64::NAN;
            let mut mrp = f64::NAN;
            for (k, x) in vm {
                if SELLK.is_match(k) && k.to_lowercase() != "price" {
                    let n = numv(x);
                    if n > 0.0 {
                        sell = n;
                    }
                }
            }
            if sell.is_nan() {
                if let Some(p) = vm.get("price").filter(|x| !x.is_null()) {
                    sell = numv(p);
                }
            }
            for (k, x) in vm {
                if MRPK.is_match(k) {
                    let n = numv(x);
                    if n > 0.0 {
                        mrp = n;
                    }
                }
            }
            if !util::is_pos(sell) || sell > 500000.0 || (mrp > 0.0 && sell > mrp) {
                continue;
            }
            let label: Vec<String> = ["title", "name", "size", "pack_size", "packSize", "variant_name", "option1", "label", "weight", "quantity"]
                .iter()
                .filter_map(|k| vm.get(*k))
                .filter(|x| x.is_string() || x.is_number())
                .map(js_string)
                .collect();
            let is_o = std::ptr::eq(v, o);
            let avail = if [vm.get("available"), vm.get("inStock"), vm.get("in_stock")].iter().any(|x| *x == Some(&Value::Bool(false))) {
                Some(false)
            } else if vm.get("available") == Some(&Value::Bool(true)) || vm.get("inStock") == Some(&Value::Bool(true)) {
                Some(true)
            } else {
                None
            };
            rows.push(Offer::new(if is_o { title.clone() } else { format!("{} {}", title, label.join(" ")) }, None, sell, mrp, avail));
        }
        if rows.is_empty() {
            return;
        }
        let vr: Vec<Offer> = rows.iter().filter(|r| r.name != *title).cloned().collect();
        let desc_src = first_truthy(o, &["description", "descriptionHtml", "technical", "composition"]).map(js_string).unwrap_or_default();
        if match_kind(title, &desc_src, want).is_some() {
            let d = first_truthy(o, &["description", "descriptionHtml"]).map(js_string).unwrap_or_default();
            let offers = (if vr.is_empty() { rows } else { vr })
                .into_iter()
                .map(|mut r| {
                    r.prod = Some(title.clone());
                    r
                })
                .collect();
            best = Some(Page { name: title.clone(), desc: strip(&d), method: String::new(), offers, url: String::new() });
        }
    });
    best
}

/// 1234567 → "12,34,567" (Indian grouping).
pub fn indian(n: f64) -> String {
    let s = util::js_num_str(js_round(n));
    if s.len() <= 3 || s.starts_with('-') {
        return s;
    }
    let (rest, last) = s.split_at(s.len() - 3);
    let mut groups: Vec<&str> = Vec::new();
    let mut r = rest;
    while r.len() > 2 {
        let (a, b) = r.split_at(r.len() - 2);
        groups.insert(0, b);
        r = a;
    }
    if !r.is_empty() {
        groups.insert(0, r);
    }
    format!("{},{}", groups.join(","), last)
}
/// Is this number shown on the page as the price (next to ₹) and NOT as MRP / struck-out price?
pub fn seen_as_price(html: &str, price: f64) -> bool {
    static SCRIPT: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"(?i)<script[\s\S]*?</script>|<style[\s\S]*?</style>"));
    static RUPEE: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"(₹|rs\.?|inr|&#8377;|&#x20b9;)\s*(?:<[^>]*>\s*)*$"));
    static MRPW: LazyLock<regex::Regex> = LazyLock::new(|| {
        util::re(
            r"(mrp|m\.r\.p|maximum retail|compare|strike|<del(?-u:\b)|<s(?-u:\b)|<strike(?-u:\b)|line-through|old[-_ ]?price|was[-_ ]?price|regular[-_ ]?price|list[-_ ]?price|actual[-_ ]?price)",
        )
    });
    if !util::is_pos(price) {
        return false;
    }
    let body = SCRIPT.replace_all(html, " ");
    let whole = js_round(price) == price;
    let fixed2 = format!("{:.2}", price);
    let mut forms: Vec<String> = if whole { vec![indian(price), util::js_num_str(price)] } else { vec![util::js_num_str(price)] };
    forms.push(fixed2.clone());
    forms.push(format!("{}.{}", indian(price.floor()), fixed2.split('.').nth(1).unwrap_or("00")));
    let mut uniq: Vec<String> = Vec::new();
    for f in forms {
        if !uniq.contains(&f) {
            uniq.push(f);
        }
    }
    for f in &uniq {
        let mut from = 0usize;
        while let Some(rel) = body[from..].find(f.as_str()) {
            let i = from + rel;
            from = i + 1;
            while from < body.len() && !body.is_char_boundary(from) {
                from += 1;
            }
            let prev = body[..i].chars().last();
            let rest = &body[i + f.len()..];
            let next = rest.chars().next();
            let next2: String = rest.chars().take(2).collect();
            if prev.map(|c| c.is_ascii_digit() || c == ',' || c == '.').unwrap_or(false) || next.map(|c| c.is_ascii_digit()).unwrap_or(false) {
                continue;
            }
            {
                let mut ch = next2.chars();
                if let (Some(a), Some(b)) = (ch.next(), ch.next()) {
                    if (a == '.' || a == ',') && b.is_ascii_digit() {
                        continue;
                    }
                }
            }
            let before_all = &body[..i];
            let before: String = {
                let units: Vec<char> = before_all.chars().collect();
                let mut n = 0;
                let mut k = units.len();
                while k > 0 && n + units[k - 1].len_utf16() <= 90 {
                    n += units[k - 1].len_utf16();
                    k -= 1;
                }
                units[k..].iter().collect::<String>().to_lowercase()
            };
            if !RUPEE.is_match(&before) {
                continue;
            }
            let last70: String = {
                let units: Vec<char> = before.chars().collect();
                let mut n = 0;
                let mut k = units.len();
                while k > 0 && n + units[k - 1].len_utf16() <= 70 {
                    n += units[k - 1].len_utf16();
                    k -= 1;
                }
                units[k..].iter().collect()
            };
            if MRPW.is_match(&last70) {
                continue;
            }
            return true;
        }
    }
    false
}
fn page_title(html: &str, meta: &HashMap<String, String>) -> String {
    static TITLE: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"(?i)<title[^>]*>([^<]*)</title>"));
    static H1: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"(?i)<h1[^>]*>([\s\S]*?)</h1>"));
    static TAG: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"<[^>]+>"));
    static WS: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"\s+"));
    let t = meta
        .get("og:title")
        .filter(|s| !s.is_empty())
        .cloned()
        .or_else(|| meta.get("twitter:title").filter(|s| !s.is_empty()).cloned())
        .or_else(|| TITLE.captures(html).map(|c| c[1].to_string()).filter(|s| !s.is_empty()))
        .or_else(|| H1.captures(html).map(|c| c[1].to_string()).filter(|s| !s.is_empty()))
        .unwrap_or_default();
    WS.replace_all(&TAG.replace_all(&decode(&t), ""), " ").trim().to_string()
}

#[derive(Clone, Debug)]
pub struct AiOffer {
    pub store: String,
    pub url: String,
    pub title: String,
    pub pack: String,
    pub price: f64,
    pub mrp: f64,
    pub in_stock: Option<Value>,
}

/// All offers we can read from one product page.
pub fn extract(html: &str, want: &Want, ai: Option<&AiOffer>) -> Page {
    static MRPWORD: LazyLock<JsRe> = LazyLock::new(|| JsRe::i(r"\bm\.?\s?r\.?\s?p\b|maximum retail"));
    let meta = meta_map(html);
    let title = page_title(html, &meta);
    let mdesc = meta.get("og:description").filter(|s| !s.is_empty()).or(meta.get("description")).cloned().unwrap_or_default();
    let (ld_name, ld_desc, ld) = ld_offers(&ld_blocks(html));
    if !ld.is_empty() {
        let mut offers = ld;
        /* some shops put the MRP in schema data — if the search saw a lower selling price that the page also shows, use it */
        if let Some(a) = ai {
            if a.price > 0.0 && a.mrp > a.price && offers.len() == 1 && (offers[0].price - a.mrp).abs() < 1.0 && seen_as_price(html, a.price) {
                offers = vec![Offer::new(offers[0].name.clone(), offers[0].prod.clone(), a.price, offers[0].price, offers[0].avail)];
            }
        }
        return Page {
            name: if ld_name.is_empty() { title } else { ld_name },
            desc: strip(if ld_desc.is_empty() { &mdesc } else { &ld_desc }),
            method: "json-ld".into(),
            offers,
            url: String::new(),
        };
    }
    let sale = meta.get("product:sale_price:amount").map(|s| num_str(s)).unwrap_or(f64::NAN);
    let og = meta.get("og:price:amount").or(meta.get("product:price:amount")).map(|s| num_str(s)).unwrap_or(f64::NAN);
    if sale > 0.0 || og > 0.0 {
        let cur = meta
            .get("og:price:currency")
            .filter(|s| !s.is_empty())
            .or(meta.get("product:price:currency").filter(|s| !s.is_empty()))
            .cloned()
            .unwrap_or_else(|| "INR".into());
        if cur.to_lowercase().contains("inr") {
            let av = meta
                .get("product:availability")
                .filter(|s| !s.is_empty())
                .or(meta.get("og:availability").filter(|s| !s.is_empty()))
                .map(|s| avail_of(Some(&json!(s))))
                .unwrap_or(None);
            return Page {
                name: title.clone(),
                desc: strip(&mdesc),
                method: "meta".into(),
                offers: vec![Offer::new(title, None, if sale > 0.0 { sale } else { og }, if sale > 0.0 && og > sale { og } else { f64::NAN }, av)],
                url: String::new(),
            };
        }
    }
    let (mp, mn) = micro_offers(html);
    if !mp.is_empty() {
        let nm = if mn.is_empty() { title.clone() } else { mn };
        return Page {
            name: nm.clone(),
            desc: strip(&mdesc),
            method: "microdata".into(),
            offers: vec![Offer::new(nm, None, mp[0], f64::NAN, None)],
            url: String::new(),
        };
    }
    if let Some(mut nx) = next_offers(html, want) {
        if !nx.offers.is_empty() {
            if nx.desc.is_empty() {
                nx.desc = strip(&mdesc);
            }
            nx.method = "next".into();
            return nx;
        }
    }
    if let Some(a) = ai {
        if a.price > 0.0 {
            let has_mrp_word = MRPWORD.is_match(html);
            if seen_as_price(html, a.price) && (!has_mrp_word || (a.mrp > a.price && html.contains(&indian(a.mrp)))) {
                let name = format!("{} {}", if a.title.is_empty() { &title } else { &a.title }, a.pack);
                return Page {
                    name: title.clone(),
                    desc: format!("{} {}", strip(&mdesc), js_slice(&strip(html), 3000)),
                    method: "page-text".into(),
                    offers: vec![Offer::new(
                        name,
                        None,
                        a.price,
                        if a.mrp > a.price { a.mrp } else { f64::NAN },
                        if a.in_stock == Some(Value::Bool(false)) { Some(false) } else { None },
                    )],
                    url: String::new(),
                };
            }
        }
    }
    Page { name: title, desc: strip(&mdesc), method: String::new(), offers: vec![], url: String::new() }
}

/* ---------- Shopify shops ---------- */
pub struct PriceState {
    not_shopify: Mutex<HashMap<String, u64>>,
    pub cache: util::TtlCache<Value>,
}
impl Default for PriceState {
    fn default() -> Self {
        PriceState { not_shopify: Mutex::new(HashMap::new()), cache: util::TtlCache::new(400) }
    }
}

fn shopify_handle(u: &str) -> Option<(String, String)> {
    static P: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"(?i)/products/([a-z0-9][a-z0-9\-_.%]*)"));
    static EXT: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"(?i)\.(js|json|html)$"));
    let x = url::Url::parse(u).ok()?;
    let c = P.captures(x.path())?;
    Some((x.origin().ascii_serialization(), EXT.replace(&c[1], "").into_owned()))
}
async fn shopify_product(origin: &str, handle: &str, timeout_ms: u64) -> Option<Page> {
    static JS: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"(?i)json|javascript"));
    let r = safe_get(&format!("{}/products/{}.js", origin, handle), timeout_ms, 1_500_000, Some("application/json")).await;
    if !r.ok || !JS.is_match(&r.ctype) {
        return None;
    }
    let j: Value = serde_json::from_str(&r.text).ok()?;
    let variants = j.get("variants")?.as_array()?;
    if !util::truthy(j.get("title")) {
        return None;
    }
    let div = if variants.first().and_then(|v| v.get("price")).map(|p| p.is_number()).unwrap_or(false) { 100.0 } else { 1.0 }; /* .js prices are numbers in paise */
    let title = decode(&js_string_opt(j.get("title")));
    let offers = variants
        .iter()
        .filter_map(|v| {
            let p = num(v.get("price")) / div;
            let c = num(v.get("compare_at_price")) / div;
            let vt = first_truthy(v, &["title", "option1"]).map(js_string).unwrap_or_default();
            let mut o = Offer::new(
                format!("{} {}", title, decode(&vt)),
                None,
                p,
                if c > p { c } else { f64::NAN },
                Some(v.get("available") != Some(&Value::Bool(false))),
            );
            o.variant_title = decode(&v.get("title").filter(|x| util::truthy(Some(x))).map(js_string).unwrap_or_default());
            if p > 0.0 {
                Some(o)
            } else {
                None
            }
        })
        .collect();
    Some(Page {
        name: title,
        desc: strip(&v_or(j.get("description"))),
        method: "shopify".into(),
        offers,
        url: format!("{}/products/{}", origin, handle),
    })
}
fn v_or(v: Option<&Value>) -> String {
    v.filter(|x| util::truthy(Some(x))).map(js_string).unwrap_or_default()
}

async fn shopify_search(host: &str, term: &str, timeout_ms: u64) -> Vec<(String, String)> {
    let st = &crate::app().prices;
    if let Some(until) = st.not_shopify.lock().unwrap().get(host) {
        if *until > util::now_ms() {
            return vec![];
        }
    }
    let scheme = if TEST_ALLOW.iter().any(|t| t == host) { "http://" } else { "https://" };
    let r = safe_get(
        &format!(
            "{}{}/search/suggest.json?q={}&resources[type]=product&resources[limit]=6&resources[options][unavailable_products]=last",
            scheme,
            host,
            util::enc_component(term)
        ),
        timeout_ms,
        800_000,
        Some("application/json"),
    )
    .await;
    let j: Option<Value> = if r.ok { serde_json::from_str(&r.text).ok() } else { None };
    let list = j.as_ref().and_then(|j| j.pointer("/resources/results/products")).and_then(|l| l.as_array());
    let Some(list) = list else {
        if r.status == 404 || (r.ok && j.is_none()) {
            st.not_shopify.lock().unwrap().insert(host.to_string(), util::now_ms() + 24 * 3_600_000);
        }
        return vec![];
    };
    list.iter()
        .filter_map(|p| {
            let h = v_or(p.get("handle"));
            if h.is_empty() {
                None
            } else {
                Some((format!("{}{}/products/{}", scheme, host, h), decode(&v_or(p.get("title")))))
            }
        })
        .collect()
}

/* ---------- the whole search ---------- */
fn host_of(u: &str) -> String {
    url::Url::parse(u).ok().and_then(|x| x.host_str().map(|h| h.strip_prefix("www.").unwrap_or(h).to_lowercase())).unwrap_or_default()
}
/// "one shop" for the 3-pages-per-shop limit (on the test machine every test shop shares one host).
fn shop_key(u: &str) -> String {
    let Ok(x) = url::Url::parse(u) else { return String::new() };
    if TEST_ALLOW.iter().any(|t| *t == host_port(&x)) {
        x.path().split('/').take(3).collect::<Vec<_>>().join("/")
    } else {
        host_of(u)
    }
}
pub fn ai_offers_from(text: &str) -> Vec<AiOffer> {
    let j = crate::ai::extract_json(text);
    let list = j.as_ref().and_then(|j| j.get("offers")).and_then(|o| o.as_array()).cloned().unwrap_or_default();
    list.iter()
        .map(|o| AiOffer {
            store: js_slice(&v_or(o.get("store")), 60),
            url: v_or(o.get("url")),
            title: js_slice(&v_or(o.get("title")), 200),
            pack: js_slice(&v_or(o.get("pack")), 40),
            price: num(o.get("price")),
            mrp: num(o.get("mrp")),
            in_stock: o.get("in_stock").cloned(),
        })
        .filter(|o| o.url.starts_with("https://"))
        .collect()
}

#[derive(Clone, Debug)]
pub struct Row {
    pub store: String,
    pub url: String,
    pub title: String,
    pub pack: String,
    pub qty: Option<f64>,
    pub unit: String,
    pub price: f64,
    pub mrp: Option<f64>,
    pub off: Option<f64>,
    pub per_unit: Option<f64>,
    pub in_stock: Option<bool>,
    pub exact: bool,
    pub method: String,
}
impl Row {
    pub fn to_json(&self) -> Value {
        let o = |v: Option<f64>| v.map(util::num).unwrap_or(Value::Null);
        json!({"store": self.store, "url": self.url, "title": self.title, "pack": self.pack, "qty": o(self.qty), "unit": self.unit, "price": util::num(self.price), "mrp": o(self.mrp), "off": o(self.off),
            "perUnit": o(self.per_unit), "inStock": self.in_stock, "match": if self.exact { "exact" } else { "same" }, "method": self.method})
    }
}
fn r2(x: f64) -> f64 {
    js_round(x * 100.0) / 100.0
}
pub fn rows_from(page: &Page, url: &str, want: &Want, method: &str) -> Vec<Row> {
    let host = host_of(url);
    let mut rows = Vec::new();
    for of in &page.offers {
        if !util::is_pos(of.price) || of.price > 300000.0 {
            continue;
        }
        let main = of.prod.as_deref().map(|p| p.is_empty() || p == page.name).unwrap_or(true); /* the page's own product, not a "related product" listed on it */
        let kind = if main { match_kind(&format!("{} {}", page.name, of.variant_title), &page.desc, want) } else { match_kind(&of.name, "", want) };
        let Some(kind) = kind else { continue };
        let pack = parse_pack(&of.variant_title).or_else(|| parse_pack(&of.name)).or_else(|| {
            if page.offers.len() == 1 {
                parse_pack(&page.name)
            } else {
                None
            }
        });
        let per = pack.as_ref().map(|p| of.price / (p.qty / 1000.0));
        let has_mrp = of.mrp > of.price;
        rows.push(Row {
            store: host.clone(),
            url: url.into(),
            title: js_slice(if page.name.is_empty() { &of.name } else { &page.name }, 160),
            pack: pack.as_ref().map(|p| p.label.clone()).unwrap_or_default(),
            qty: pack.as_ref().map(|p| p.qty),
            unit: pack.as_ref().map(|p| p.unit.to_string()).unwrap_or_else(|| if want.fert { "g".into() } else { String::new() }),
            price: r2(of.price),
            mrp: if has_mrp { Some(r2(of.mrp)) } else { None },
            off: if has_mrp { Some(js_round((1.0 - of.price / of.mrp) * 100.0)) } else { None },
            per_unit: per.filter(|p| *p != 0.0 && !p.is_nan()).map(js_round),
            in_stock: of.avail,
            exact: kind == Kind::Exact,
            method: if page.method.is_empty() { method.into() } else { page.method.clone() },
        });
    }
    rows
}

struct Ctx {
    want: Want,
    t0: Instant,
    budget: u64,
    rows: Mutex<Vec<Row>>,
    seen: Mutex<HashSet<String>>,
    per_host: Mutex<HashMap<String, u32>>,
    google: Mutex<usize>,
    shops: Mutex<usize>,
    pages: Mutex<usize>,
    note: Mutex<String>,
}
impl Ctx {
    fn left(&self) -> i64 {
        self.budget as i64 - self.t0.elapsed().as_millis() as i64
    }
    fn tl(&self, cap: i64) -> u64 {
        cap.min(self.left()).max(0) as u64
    }
    fn add(&self, r: Vec<Row>) {
        self.rows.lock().unwrap().extend(r);
    }
    fn page(&self) {
        *self.pages.lock().unwrap() += 1;
    }
}

async fn take_page(c: &Ctx, url: &str, ai: Option<&AiOffer>) {
    static HTML: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"(?i)html|xml"));
    {
        let mut s = c.seen.lock().unwrap();
        if s.contains(url) || c.left() < 1500 {
            return;
        }
        s.insert(url.to_string());
    }
    if let Some((origin, handle)) = shopify_handle(url) {
        if let Some(p) = shopify_product(&origin, &handle, c.tl(7000)).await {
            c.page();
            c.add(rows_from(&p, &p.url, &c.want, "shopify"));
            return;
        }
    }
    let r = safe_get(url, c.tl(8000), 3_000_000, None).await;
    dbg_p!(
        "page {} {}",
        url,
        if r.ok {
            "ok".to_string()
        } else if !r.error.is_empty() {
            r.error.clone()
        } else {
            r.status.to_string()
        }
    );
    if !r.ok || !HTML.is_match(&r.ctype) || NOT_SHOP.is_match(&host_of(&r.url)) {
        return;
    }
    c.page();
    let page = extract(&r.text, &c.want, ai);
    let got = rows_from(&page, &r.url, &c.want, &page.method);
    dbg_p!("  read {} {} offers {} kept", if page.method.is_empty() { "no price data" } else { &page.method }, page.offers.len(), got.len());
    c.add(got);
}

async fn google_page(cr: &Ctx, by_host: &HashMap<String, Vec<AiOffer>>, url: String, aio: Option<AiOffer>) {
    static HTML: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"(?i)html|xml"));
    if cr.left() < 2000 {
        return;
    }
    if url.contains("grounding-api-redirect") {
        /* resolve Google's redirect link to the real page first */
        let r = safe_get(&url, cr.tl(8000), 3_000_000, None).await;
        dbg_p!(
            "google link …{} → {} {}",
            url.chars().rev().take(40).collect::<String>().chars().rev().collect::<String>(),
            if r.url.is_empty() { "-" } else { &r.url },
            if r.ok {
                "ok".to_string()
            } else if !r.error.is_empty() {
                r.error.clone()
            } else {
                r.status.to_string()
            }
        );
        if r.url.is_empty() || NOT_SHOP.is_match(&host_of(&r.url)) {
            return;
        }
        let h = host_of(&r.url);
        let sk = shop_key(&r.url);
        {
            let mut ph = cr.per_host.lock().unwrap();
            let n = ph.entry(sk).or_insert(0);
            *n += 1;
            if *n > 3 {
                return;
            }
        }
        let base = |u: &str| u.split('?').next().unwrap_or("").to_string();
        let list = by_host.get(&h).cloned().unwrap_or_default();
        let aio2 = list.iter().find(|o| base(&o.url) == base(&r.url)).cloned().or_else(|| if list.len() == 1 { Some(list[0].clone()) } else { None });
        {
            let mut s = cr.seen.lock().unwrap();
            if s.contains(&r.url) {
                return;
            }
            s.insert(r.url.clone());
        }
        if let Some((origin, handle)) = shopify_handle(&r.url) {
            if let Some(p) = shopify_product(&origin, &handle, cr.tl(7000)).await {
                cr.page();
                cr.add(rows_from(&p, &p.url, &cr.want, "shopify"));
                return;
            }
        }
        if !r.ok || !HTML.is_match(&r.ctype) {
            return;
        }
        cr.page();
        let page = extract(&r.text, &cr.want, aio2.as_ref());
        let got = rows_from(&page, &r.url, &cr.want, &page.method);
        dbg_p!(
            "  page {} {} {} offers {} kept",
            r.url,
            if page.method.is_empty() { "no price data" } else { &page.method },
            page.offers.len(),
            got.len()
        );
        cr.add(got);
        return;
    }
    {
        let mut ph = cr.per_host.lock().unwrap();
        let n = ph.entry(shop_key(&url)).or_insert(0);
        *n += 1;
        if *n > 3 {
            return;
        }
    }
    take_page(cr, &url, aio.as_ref()).await;
}

/// The whole price search. `grounded`: use Google Search through Gemini (when a Gemini key is set).
pub async fn find_prices(q: &str, tech: &str, kind: &str, grounded: bool, timeout_ms: u64) -> Value {
    let want = build_want(q, tech, kind);
    let want_json = json!({"tokens": want.tokens, "actives": want.actives.iter().map(|(n, p)| json!({"n": n, "pct": agri::pct_json(*p)})).collect::<Vec<_>>(), "grade": want.grade, "fert": want.fert});
    let checked_at = util::iso(util::now_ms());
    if want.tokens.is_empty() && want.actives.is_empty() && want.grade.is_empty() {
        return json!({"rows": [], "checkedAt": checked_at, "searched": {"google": 0, "shops": 0, "pages": 0}, "note": "unclear", "want": want_json});
    }
    let c = Arc::new(Ctx {
        want,
        t0: Instant::now(),
        budget: timeout_ms,
        rows: Mutex::new(vec![]),
        seen: Mutex::new(HashSet::new()),
        per_host: Mutex::new(HashMap::new()),
        google: Mutex::new(0),
        shops: Mutex::new(0),
        pages: Mutex::new(0),
        note: Mutex::new(String::new()),
    });
    let w = &c.want;
    /* (b) Shopify agri shops: search by brand and by technical */
    let mut terms: Vec<String> = Vec::new();
    if !w.tokens.is_empty() {
        terms.push(w.tokens.join(" "));
    }
    static SPLIT: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"[\s(-]"));
    if !w.actives.is_empty() {
        terms.push(
            w.actives
                .iter()
                .map(|(n, p)| {
                    format!("{}{}", SPLIT.split(n).next().unwrap_or(""), p.map(|x| format!(" {}", util::js_num_str(x))).unwrap_or_default())
                })
                .collect::<Vec<_>>()
                .join(" "),
        );
    } else if w.fert && !w.grade.is_empty() {
        terms.push(if w.grade == "urea" { "urea".into() } else { w.grade.replace('-', ":") });
    }
    let terms = Arc::new(terms);
    let c1 = c.clone();
    let shop_task =
        futures_util::stream::StreamExt::for_each_concurrent(futures_util::stream::iter(STORES.iter().take(6).cloned()), 4, move |host: String| {
            let (cr, terms) = (c1.clone(), terms.clone());
            async move {
                for term in terms.iter().take(2) {
                    if cr.left() < 3000 {
                        return;
                    }
                    let list = shopify_search(&host, term, cr.tl(6000)).await;
                    if !list.is_empty() {
                        *cr.shops.lock().unwrap() += 1;
                    }
                    let keep: Vec<(String, String)> =
                        list.into_iter().filter(|(_, t)| match_kind(t, "", &cr.want).is_some() || !cr.want.actives.is_empty()).take(3).collect();
                    let cr2 = cr.clone();
                    futures_util::stream::StreamExt::for_each_concurrent(futures_util::stream::iter(keep), 3, move |(u, _): (String, String)| {
                        let cr = cr2.clone();
                        async move {
                            take_page(&cr, &u, None).await;
                        }
                    })
                    .await;
                }
            }
        });
    /* (a) Google Search through Gemini: real product pages (grounding links) + the prices it saw (only used if the page confirms) */
    let c2 = c.clone();
    let google_task = async move {
        let cr = c2;
        if !grounded {
            return;
        }
        let w = &cr.want;
        let sys = "You find where an agricultural input is sold online in India and at what CURRENT SELLING PRICE. The selling price is the price the buyer pays now — never the MRP or the struck-out \"compare at\" price. Use Google Search. Never guess a URL or a price.";
        let tech_line = if !w.tech.is_empty() {
            w.tech.clone()
        } else {
            let t = w
                .actives
                .iter()
                .map(|(n, p)| format!("{}{}", n, p.map(|x| format!(" {}%", util::js_num_str(x))).unwrap_or_default()))
                .collect::<Vec<_>>()
                .join(" + ");
            if t.is_empty() {
                "-".into()
            } else {
                t
            }
        };
        let prompt = format!("TASK: PRICE_SEARCH\nPRODUCT: {}\nTECHNICAL: {}\nKIND: {}\n\
Search Indian online shops that sell farm inputs (for example BigHaat, AgroStar, IFFCO Bazar, Katyayani Organics, Kisan Shop, DeHaat, Amazon.in, Flipkart, Moglix, JioMart) for this exact product{}. Skip B2B quote sites (IndiaMART, TradeIndia, Justdial).\n\
Reply ONLY with JSON: {{\"offers\":[{{\"store\":\"\",\"url\":\"<product page URL>\",\"title\":\"<product title on that page>\",\"pack\":\"<pack size, e.g. 150 ml>\",\"price\":<selling price in rupees, number>,\"mrp\":<MRP in rupees or 0>,\"in_stock\":true}}]}}",
            w.q, tech_line, if w.fert { "fertilizer" } else { "pesticide" }, if !w.actives.is_empty() { " and for other brands with exactly the same technical and strength" } else { "" });
        let g = match crate::ai::gemini_search(sys, &prompt).await {
            Ok(g) => g,
            Err(e) => {
                let mut n = cr.note.lock().unwrap();
                if n.is_empty() {
                    *n = if e.code == "no_gemini" { "no_gemini".into() } else { "search_failed".into() };
                }
                return;
            }
        };
        *cr.google.lock().unwrap() = g.sources.len();
        let ai: Vec<AiOffer> = ai_offers_from(&g.text).into_iter().filter(|o| !NOT_SHOP.is_match(&host_of(&o.url))).collect();
        let mut by_host: HashMap<String, Vec<AiOffer>> = HashMap::new();
        for o in &ai {
            by_host.entry(host_of(&o.url)).or_default().push(o.clone());
        }
        let mut cands: Vec<(String, Option<AiOffer>)> = Vec::new();
        for (u, _) in &g.sources {
            if u.is_empty() {
                continue;
            }
            if u.contains("grounding-api-redirect") || !NOT_SHOP.is_match(&host_of(u)) {
                cands.push((u.clone(), None));
            }
        }
        for o in ai {
            cands.push((o.url.clone(), Some(o)));
        }
        let by_host = Arc::new(by_host);
        let cr0 = cr.clone();
        futures_util::stream::StreamExt::for_each_concurrent(
            futures_util::stream::iter(cands.into_iter().take(14)),
            5,
            move |(url, aio): (String, Option<AiOffer>)| {
                let (cr, by_host) = (cr0.clone(), by_host.clone());
                async move {
                    google_page(&cr, &by_host, url, aio).await;
                }
            },
        )
        .await;
    };
    let _ = tokio::time::timeout(Duration::from_millis(timeout_ms.saturating_sub(500).max(1000)), futures_util::future::join(shop_task, google_task))
        .await;

    /* one row per shop + pack + price; best value first */
    let rows = c.rows.lock().unwrap().clone();
    let mut seen = HashSet::new();
    let mut list: Vec<Row> = Vec::new();
    for r in rows {
        let k = format!("{}|{}|{}|{}", r.store, r.qty.map(util::js_num_str).unwrap_or_default(), util::js_num_str(r.price), r.exact);
        if seen.insert(k) {
            list.push(r);
        }
    }
    let cmp = |a: &Row, b: &Row| -> std::cmp::Ordering {
        use std::cmp::Ordering::*;
        let (ao, bo) = (a.in_stock == Some(false), b.in_stock == Some(false));
        if ao != bo {
            return if ao { Greater } else { Less };
        }
        match (a.per_unit, b.per_unit) {
            (None, None) => a.price.partial_cmp(&b.price).unwrap_or(Equal),
            (None, Some(_)) => Greater,
            (Some(_), None) => Less,
            (Some(x), Some(y)) => x.partial_cmp(&y).unwrap_or(Equal),
        }
    };
    let mut exact: Vec<Row> = list.iter().filter(|r| r.exact).cloned().collect();
    exact.sort_by(cmp);
    exact.truncate(10);
    let mut same: Vec<Row> = list.iter().filter(|r| !r.exact).cloned().collect();
    same.sort_by(cmp);
    same.truncate(10);
    let ok = |r: &&Row| r.in_stock != Some(false) && r.per_unit.is_some();
    let best = exact.iter().find(ok).map(|r| r.to_json()).unwrap_or(Value::Null);
    let best_same = same.iter().find(ok).map(|r| r.to_json()).unwrap_or(Value::Null);
    let all: Vec<Value> = exact.iter().chain(same.iter()).map(|r| r.to_json()).collect();
    let note = c.note.lock().unwrap().clone();
    json!({"rows": all, "checkedAt": checked_at, "searched": {"google": *c.google.lock().unwrap(), "shops": *c.shops.lock().unwrap(), "pages": *c.pages.lock().unwrap()}, "note": note, "want": want_json, "best": best, "bestSame": best_same})
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn packs() {
        assert_eq!(parse_pack("Coragen 150 ml").unwrap().qty, 150.0);
        assert_eq!(parse_pack("1 ltr").unwrap().label, "1 L");
        assert_eq!(parse_pack("30 ml x 5").unwrap().qty, 150.0);
        assert_eq!(parse_pack("Coragen 60ml (Pack of 8)").unwrap().qty, 480.0);
        assert_eq!(parse_pack("1600 gms (pack of 800 gms × 2)").unwrap().qty, 1600.0);
        assert_eq!(parse_pack("45 kg bag").unwrap().label, "45 kg");
        assert!(parse_pack("no size").is_none());
    }
    #[test]
    fn indian_grouping() {
        assert_eq!(indian(1234567.0), "12,34,567");
        assert_eq!(indian(445.0), "445");
        assert_eq!(indian(1350.0), "1,350");
    }
    #[test]
    fn private_addresses() {
        for ip in ["127.0.0.1", "10.1.2.3", "192.168.1.1", "169.254.169.254", "::1", "fd00::1", "::ffff:10.0.0.1", "100.64.0.1"] {
            assert!(private_ip(ip.parse().unwrap()), "{}", ip);
        }
        for ip in ["8.8.8.8", "142.250.1.1", "2606:4700::1111"] {
            assert!(!private_ip(ip.parse().unwrap()), "{}", ip);
        }
        assert!(!url_allowed(&url::Url::parse("http://example.com/").unwrap()));
        assert!(!url_allowed(&url::Url::parse("https://127.0.0.1/").unwrap()));
        assert!(!url_allowed(&url::Url::parse("https://intranet/").unwrap()));
        assert!(url_allowed(&url::Url::parse("https://www.bighaat.com/products/x").unwrap()));
    }
    #[test]
    fn seen_price() {
        assert!(seen_as_price("<span>₹ 1,350</span>", 1350.0));
        assert!(!seen_as_price("<span>MRP ₹ 1,350</span>", 1350.0));
        assert!(!seen_as_price("<del>₹1350</del>", 1350.0));
    }
}
