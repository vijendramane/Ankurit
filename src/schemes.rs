//! Government schemes (योजना): matched to the farmer's profile with a live Google-checked AI answer, plus the "what is new" feed.

use crate::ai::{self, AiErr};
use crate::app;
use crate::util::{self, js_slice, js_string, js_string_opt, now_ms, TtlCache};
use axum::body::Body;
use axum::http::Response;
use serde_json::{json, Value};
use std::sync::LazyLock;

pub struct SchemeState {
    cache: TtlCache<Value>,
    upd: TtlCache<Value>,
}
impl Default for SchemeState {
    fn default() -> Self {
        SchemeState { cache: TtlCache::new(300), upd: TtlCache::new(100) }
    }
}

pub fn lang_name(l: &str) -> Option<&'static str> {
    match l {
        "mr" => Some("Marathi (मराठी)"),
        "hi" => Some("Hindi (हिंदी)"),
        "en" => Some("English"),
        _ => None,
    }
}

static OFFICIAL_HOST: LazyLock<regex::Regex> = LazyLock::new(|| {
    util::re(
        r"(?i)(^|\.)(gov\.in|nic\.in|india\.gov\.in|myscheme\.gov\.in|mygov\.in|nabard\.org|rbi\.org\.in|sbi\.co\.in|agricoop\.nic\.in|icar\.org\.in|ac\.in)$",
    )
});
pub fn official_url(u: Option<&Value>) -> String {
    let s = js_string_opt(u);
    match url::Url::parse(&s) {
        Ok(x) if (x.scheme() == "http" || x.scheme() == "https") && x.host_str().map(|h| OFFICIAL_HOST.is_match(h)).unwrap_or(false) => x.to_string(),
        _ => String::new(),
    }
}

fn strip_bad(s: &str) -> String {
    s.chars().filter(|c| !matches!(c, '<' | '>' | '{' | '}' | '`')).collect()
}
fn clean(v: Option<&Value>, n: usize) -> String {
    js_slice(&strip_bad(&js_string_opt(v)), n)
}
fn str_n(v: Option<&Value>, n: usize) -> String {
    js_slice(&js_string_opt(v), n)
}
fn list_of(v: Option<&Value>, max: usize, n: usize) -> Vec<String> {
    v.and_then(|x| x.as_array()).map(|l| l.iter().take(max).map(|x| clean(Some(x), n)).collect()).unwrap_or_default()
}
fn clamp_num(v: Option<&Value>, hi: f64) -> Value {
    let f = util::js_num(v);
    let f = if f.is_nan() || f == 0.0 { 0.0 } else { f };
    util::num(f.min(hi).max(0.0))
}
fn has_state(v: Option<&Value>) -> bool {
    js_string_opt(v).to_lowercase().contains("state") || (v.is_none() && false)
}
fn note_of(e: &AiErr) -> &'static str {
    if e.code == "no_gemini" {
        "no_gemini"
    } else if e.search_refused {
        "search_off"
    } else {
        "search_failed"
    }
}
fn sources_json(s: &[(String, String)], n: usize) -> Value {
    Value::Array(s.iter().take(n).map(|(u, t)| json!({"url": u, "title": t})).collect())
}

pub async fn handle(raw: Result<bytes::Bytes, ()>) -> Response<Body> {
    let body: Value = match raw {
        Ok(b) => {
            let t = String::from_utf8_lossy(&b);
            let t = if t.is_empty() { "{}".into() } else { t };
            match serde_json::from_str(&t) {
                Ok(v) => v,
                Err(_) => return util::json(400, &json!({"error": "bad request"}), None),
            }
        }
        Err(_) => return util::json(400, &json!({"error": "bad request"}), None),
    };
    if body.is_null() {
        return util::json(500, &json!({"error": "server_error", "code": "server_error"}), None);
    }
    if body.get("mode").and_then(|m| m.as_str()) == Some("updates") {
        return updates(&body).await;
    }
    let a = app();
    let p = body.get("profile").filter(|p| util::truthy(Some(p))).cloned().unwrap_or(json!({}));
    let lang = body.get("lang").and_then(|l| l.as_str()).filter(|l| lang_name(l).is_some()).unwrap_or("mr").to_string();
    let g = |k: &str| p.get(k);
    let state = {
        let s = clean(g("state"), 80);
        if s.is_empty() {
            "Maharashtra".to_string()
        } else {
            s
        }
    };
    let prof = json!({
        "state": state, "district": clean(g("district"), 80), "taluka": clean(g("taluka"), 80), "landAcres": clamp_num(g("land"), 1000.0),
        "ownership": clean(g("own"), 80), "category": clean(g("cat"), 80), "gender": clean(g("gender"), 80), "age": clamp_num(g("age"), 110.0),
        "crops": list_of(g("crops"), 12, 40), "irrigation": clean(g("irr"), 80),
        "farmerId": clean(g("fid"), 80), "kcc": clean(g("kcc"), 80), "aadhaarBank": clean(g("bank"), 80), "income": clean(g("income"), 80), "interests": list_of(g("need"), 12, 40),
        "already": clean(g("already"), 300), "livestock": clean(g("stock"), 120)
    });
    let today = util::ist_today();
    let ckey = util::hash_key(&json!([prof, lang, today]).to_string());
    if let Some(mut hit) = a.schemes.cache.get(&ckey, 12 * 3_600_000) {
        hit["cached"] = json!(true);
        return util::json(200, &hit, None);
    }

    let lname = lang_name(&lang).unwrap();
    let not_stated = match lang.as_str() {
        "en" => "Not stated officially",
        "hi" => "आधिकारिक रूप से उपलब्ध नहीं",
        _ => "अधिकृत माहिती उपलब्ध नाही",
    };
    let system = format!("You are a careful Indian government-schemes adviser for farmers. Today is {}. Use Google Search to check CURRENT official information \
(myscheme.gov.in, pmkisan.gov.in, pmfby.gov.in, agriwelfare.gov.in, mahadbt.maharashtra.gov.in, krishi.maharashtra.gov.in, the state agriculture department, NABARD, banks for KCC). \
Never invent amounts, dates, fees, links or rules. If something is not stated in an official or reliable source, write exactly \"{}\". \
Prefer schemes that are open now or run every season. Mark closed/ended schemes as such. Write all text values in {} (keep scheme official names also in English in brackets).", today, not_stated, lname);
    let prompt = format!("Farmer profile (JSON): {}\n\n\
Find the government schemes (central + {} state) this farmer is eligible for or likely eligible for — farming, irrigation, machinery, insurance, credit, income support, horticulture, livestock, solar pump, storage, organic, as relevant to the profile. \
Give 6 to 12 schemes, best match first. For each, check the eligibility rules against the profile and say clearly why it matches or what must be checked.\n\n\
Reply ONLY with JSON in this shape:\n\
{{\"schemes\":[{{\"name\":\"\",\"name_en\":\"\",\"level\":\"central|state\",\"dept\":\"\",\"status\":\"open|seasonal|closed|unknown\",\"match\":\"eligible|likely|check\",\"why\":\"\",\"benefit\":\"\",\"amount\":\"\",\"documents\":[\"\"],\"steps\":[\"\"],\"apply_where\":\"\",\"apply_link\":\"https://...\",\"time\":\"\",\"cost\":\"\",\"deadline\":\"\",\"helpline\":\"\",\"notes\":\"\"}}],\
\"common_documents\":[\"\"],\"tips\":[\"\"]}}\n\
Rules: \"amount\" = exact official subsidy/benefit amount or % with cap; \"time\" = how long approval/payment usually takes as officially stated; \"cost\" = application fee or CSC charge (say free if officially free); \"apply_link\" must be an official page you found.", prof, prof["state"].as_str().unwrap_or(""));

    let mut out: Option<Value> = None;
    let mut grounded = false;
    let mut sources: Vec<(String, String)> = vec![];
    let mut queries: Vec<String> = vec![];
    let mut note = "";
    match ai::gemini_search(&system, &prompt).await {
        Ok(r) => {
            out = ai::extract_json(&r.text);
            sources = r.sources;
            queries = r.queries;
            grounded = !sources.is_empty();
            if out.is_none() {
                eprintln!("[ankurit] schemes live search failed: bad_json");
                note = "search_failed";
            }
        }
        Err(e) => {
            eprintln!("[ankurit] schemes live search failed: {}", e.msg);
            note = note_of(&e);
        }
    }
    if out.is_none() {
        if note.is_empty() {
            note = "search_failed";
        }
        out = ai::plain_ai(&system.replace("Use Google Search to check", "Use your best knowledge of"), &prompt)
            .await
            .ok()
            .and_then(|t| ai::extract_json(&t));
        if out.is_none() {
            return util::json(502, &json!({"error": "ai_failed", "code": "ai_failed"}), None);
        }
        if grounded { /* a search that answered without JSON is not a grounded result */ }
    }
    let out = out.unwrap();
    let schemes: Vec<Value> = out.get("schemes").and_then(|s| s.as_array()).map(|l| l.iter().take(14).map(|s| {
        let arr = |v: Option<&Value>| -> Vec<String> { let items: Vec<Value> = match v { Some(Value::Array(l)) => l.clone(), Some(x) if util::truthy(Some(x)) => vec![x.clone()], _ => vec![] }; items.iter().map(|x| js_slice(&js_string(x), 300)).filter(|x| !x.is_empty()).take(20).collect() };
        let pick = |v: Option<&Value>, opts: &[&str], dflt: &str| -> String { match v.and_then(|x| x.as_str()) { Some(x) if opts.contains(&x) => x.to_string(), _ => dflt.to_string() } };
        json!({"name": str_n(s.get("name"), 160), "name_en": str_n(s.get("name_en"), 160), "level": if has_state(s.get("level")) { "state" } else { "central" }, "dept": str_n(s.get("dept"), 160),
            "status": pick(s.get("status"), &["open", "seasonal", "closed"], "unknown"), "match": pick(s.get("match"), &["eligible", "likely", "check"], "check"),
            "why": str_n(s.get("why"), 600), "benefit": str_n(s.get("benefit"), 600), "amount": str_n(s.get("amount"), 300), "documents": arr(s.get("documents")), "steps": arr(s.get("steps")), "apply_where": str_n(s.get("apply_where"), 300),
            "apply_link": official_url(s.get("apply_link")), "time": str_n(s.get("time"), 200), "cost": str_n(s.get("cost"), 200), "deadline": str_n(s.get("deadline"), 200), "helpline": str_n(s.get("helpline"), 120), "notes": str_n(s.get("notes"), 600)})
    }).filter(|s| s["name"].as_str().map(|n| !n.is_empty()).unwrap_or(false)).collect()).unwrap_or_default();
    let strs = |k: &str, n: usize| -> Vec<String> {
        out.get(k).and_then(|v| v.as_array()).map(|l| l.iter().take(n).map(js_string).collect()).unwrap_or_default()
    };
    let data = json!({"date": today, "grounded": grounded, "note": note, "schemes": schemes, "common_documents": strs("common_documents", 15), "tips": strs("tips", 8),
        "sources": sources_json(&sources, 20), "queries": queries.iter().take(10).collect::<Vec<_>>()});
    if !schemes.is_empty() {
        a.schemes.cache.set(&ckey, data.clone());
    }
    let _ = now_ms();
    util::json(200, &data, None)
}

/// New / upcoming schemes feed (योजना अपडेट). Only answered from a live Google Search — never from memory.
async fn updates(body: &Value) -> Response<Body> {
    let a = app();
    let lang = body.get("lang").and_then(|l| l.as_str()).filter(|l| lang_name(l).is_some()).unwrap_or("mr").to_string();
    let state = {
        let s = js_slice(&strip_bad(&js_string(body.get("state").filter(|v| util::truthy(Some(v))).unwrap_or(&json!("Maharashtra")))), 60);
        if s.is_empty() {
            "Maharashtra".to_string()
        } else {
            s
        }
    };
    let today = util::ist_today();
    let ckey = format!("{}|{}|{}", state, lang, today);
    if let Some(mut hit) = a.schemes.upd.get(&ckey, 8 * 3_600_000) {
        hit["cached"] = json!(true);
        return util::json(200, &hit, None);
    }
    let lname = lang_name(&lang).unwrap();
    let system = format!("You report agriculture scheme news for Indian farmers. Today is {}. Use Google Search and rely on official sources first \
(pib.gov.in, agriwelfare.gov.in, myscheme.gov.in, pmkisan.gov.in, pmfby.gov.in, the {} agriculture department, mahadbt.maharashtra.gov.in, state government resolutions), then reliable newspapers. \
Never invent schemes, amounts, dates or links. Write all text values in {} (keep official scheme names also in English in brackets).", today, state, lname);
    let prompt = format!("List what is NEW for farmers in schemes during roughly the last 60 days, for central government and {}: newly announced schemes, schemes whose application window just opened or opens soon, approaching deadlines, increased benefit amounts, and new instalment dates. \
Give 4 to 10 items, most useful and most recent first. Skip anything you could not confirm from a source.\n\
Reply ONLY with JSON: {{\"updates\":[{{\"title\":\"\",\"name_en\":\"\",\"kind\":\"new|open|upcoming|deadline|change|instalment\",\"level\":\"central|state\",\"what\":\"<2 short sentences: what changed and who benefits>\",\"date\":\"<announcement or key date as written in the source>\",\"deadline\":\"\",\"benefit\":\"\",\"link\":\"https://...\"}}]}}", state);
    let fail = |e: &AiErr| {
        eprintln!("[ankurit] scheme updates failed: {}", e.msg);
        util::json(200, &json!({"date": today, "state": state, "grounded": false, "updates": [], "note": note_of(e)}), None)
    };
    let r = match ai::gemini_search(&system, &prompt).await {
        Ok(r) => r,
        Err(e) => return fail(&e),
    };
    let out = ai::extract_json(&r.text).unwrap_or(json!({}));
    if r.sources.is_empty() {
        let mut e = AiErr::plain("no sources");
        e.search_refused = true;
        return fail(&e);
    }
    let kinds = ["new", "open", "upcoming", "deadline", "change", "instalment"];
    let updates: Vec<Value> = out.get("updates").and_then(|u| u.as_array()).map(|l| l.iter().take(12).map(|u| json!({
        "title": str_n(u.get("title"), 180), "name_en": str_n(u.get("name_en"), 160),
        "kind": u.get("kind").and_then(|k| k.as_str()).filter(|k| kinds.contains(k)).unwrap_or("new"),
        "level": if has_state(u.get("level")) { "state" } else { "central" },
        "what": str_n(u.get("what"), 500), "date": str_n(u.get("date"), 80), "deadline": str_n(u.get("deadline"), 120), "benefit": str_n(u.get("benefit"), 240), "link": official_url(u.get("link"))
    })).filter(|u| u["title"].as_str().map(|t| !t.is_empty()).unwrap_or(false)).collect()).unwrap_or_default();
    let data = json!({"date": today, "state": state, "grounded": true, "updates": updates, "sources": sources_json(&r.sources, 16)});
    if !updates.is_empty() {
        a.schemes.upd.set(&ckey, data.clone());
    }
    util::json(200, &data, None)
}
