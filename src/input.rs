//! औषध व खत तपासणी — pesticide & fertiliser check.
//! GET /api/input?mode=info&q=&tech=&crop=&cropn=&lang=  → everything about the product (Google-checked AI) + fixed-list checks
//! GET /api/input?mode=prices&q=&tech=&kind=              → online SELLING prices verified on each shop's own page

use crate::agri::{self, Found};
use crate::ai;
use crate::app;
use crate::schemes::lang_name;
use crate::util::{self, js_slice, js_string, q, TtlCache};
use axum::body::Body;
use axum::http::{HeaderMap, Response};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::LazyLock;

pub struct InputState {
    info: TtlCache<Value>,
}
impl Default for InputState {
    fn default() -> Self {
        InputState { info: TtlCache::new(400) }
    }
}

fn qclean(v: &str, n: usize) -> String {
    static BAD: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"[<>{}`\\]"));
    static WS: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"\s+"));
    js_slice(WS.replace_all(&BAD.replace_all(v, " "), " ").trim(), n)
}
const CATS: [&str; 12] = [
    "insecticide",
    "fungicide",
    "herbicide",
    "acaricide",
    "nematicide",
    "bactericide",
    "pgr",
    "bio-pesticide",
    "fertilizer",
    "bio-fertilizer",
    "micronutrient",
    "other",
];

/* ---------- the AI answer, cleaned to a fixed shape ---------- */
fn st(v: Option<&Value>, n: usize) -> String {
    let s = match v {
        None | Some(Value::Null) | Some(Value::Object(_)) | Some(Value::Array(_)) => String::new(),
        Some(x) => js_string(x),
    };
    js_slice(s.trim(), n)
}
fn arr(v: Option<&Value>, n: usize, len: usize) -> Vec<String> {
    let items: Vec<Value> = match v {
        Some(Value::Array(l)) => l.clone(),
        Some(x) if util::truthy(Some(x)) => vec![x.clone()],
        _ => vec![],
    };
    items.iter().map(|x| st(Some(x), len)).filter(|x| !x.is_empty()).take(n).collect()
}
fn objs(v: Option<&Value>, n: usize, f: impl Fn(&Value) -> Value, key: &str) -> Vec<Value> {
    let l: Vec<&Value> = match v {
        Some(Value::Array(l)) => l.iter().filter(|x| x.is_object() || x.is_array()).take(n).collect(),
        _ => vec![],
    };
    l.into_iter().map(f).filter(|x| x[key].as_str().map(|s| !s.is_empty()).unwrap_or(false)).collect()
}
fn pick_lower(v: Option<&Value>, allowed: &[&str]) -> String {
    let s = v.filter(|x| util::truthy(Some(x))).map(js_string).unwrap_or_default().to_lowercase();
    if allowed.contains(&s.as_str()) {
        s
    } else {
        String::new()
    }
}

pub fn clean_info(o: &Value) -> Value {
    let empty = json!({});
    let o = if o.is_object() || o.is_array() { o } else { &empty };
    let g = |k: &str| o.get(k);
    let c = g("for_my_crop").filter(|x| x.is_object() || x.is_array()).unwrap_or(&empty);
    let f = g("fertilizer").filter(|x| x.is_object() || x.is_array()).unwrap_or(&empty);
    let kind = g("kind").and_then(|k| k.as_str()).filter(|k| ["pesticide", "fertilizer", "bio", "pgr", "other"].contains(k)).unwrap_or("other");
    json!({
        "found": g("found") != Some(&Value::Bool(false)), "kind": kind, "product": st(g("product"), 120), "product_en": st(g("product_en"), 120), "company": st(g("company"), 120), "technical": st(g("technical"), 200),
        "category": pick_lower(g("category"), &CATS), "formulation": st(g("formulation"), 60),
        "toxicity": pick_lower(g("toxicity"), &["red", "yellow", "blue", "green"]),
        "summary": st(g("summary"), 700), "how_it_works": st(g("how_it_works"), 500),
        "for_my_crop": {
            "approved": match c.get("approved") { Some(Value::Bool(b)) => Value::Bool(*b), _ => Value::Null },
            "pests": arr(c.get("pests"), 8, 120), "dose_per_acre": st(c.get("dose_per_acre"), 120), "dose_per_pump": st(c.get("dose_per_pump"), 120),
            "water_per_acre": st(c.get("water_per_acre"), 80), "phi_days": st(c.get("phi_days"), 60), "max_sprays": st(c.get("max_sprays"), 60), "interval_days": st(c.get("interval_days"), 60), "stage": st(c.get("stage"), 200), "source": st(c.get("source"), 160)
        },
        "targets": objs(g("targets"), 8, |x| json!({"crop": st(x.get("crop"), 60), "pests": arr(x.get("pests"), 6, 100), "dose_per_acre": st(x.get("dose_per_acre"), 100), "phi_days": st(x.get("phi_days"), 40)}), "crop"),
        "how_to_use": arr(g("how_to_use"), 8, 300), "best_time": st(g("best_time"), 300), "dont_mix": arr(g("dont_mix"), 6, 160), "compatible": arr(g("compatible"), 6, 160),
        "safety": arr(g("safety"), 8, 300), "first_aid": st(g("first_aid"), 500), "antidote": st(g("antidote"), 300), "bees_fish": st(g("bees_fish"), 300), "storage": st(g("storage"), 400), "genuine_check": arr(g("genuine_check"), 6, 300),
        "same_ingredient_brands": objs(g("same_ingredient_brands"), 8, |x| json!({"brand": st(x.get("brand"), 80), "company": st(x.get("company"), 80)}), "brand"),
        "alternatives": objs(g("alternatives"), 6, |x| json!({"name": st(x.get("name"), 100), "technical": st(x.get("technical"), 160), "why": st(x.get("why"), 300)}), "name"),
        "organic_options": objs(g("organic_options"), 5, |x| json!({"name": st(x.get("name"), 100), "dose": st(x.get("dose"), 160), "why": st(x.get("why"), 300)}), "name"),
        "fertilizer": {
            "npk": st(f.get("npk"), 40), "nutrients": objs(f.get("nutrients"), 10, |x| json!({"name": st(x.get("name"), 40), "pct": st(x.get("pct"), 20)}), "name"),
            "type": st(f.get("type"), 40), "how_to_use": arr(f.get("how_to_use"), 6, 300), "dose_for_crop": st(f.get("dose_for_crop"), 300), "dont_mix": arr(f.get("dont_mix"), 6, 160)
        },
        "best_choice": st(g("best_choice"), 600), "warnings": arr(g("warnings"), 6, 300)
    })
}

/// Add the fixed-list facts: legal status in India, mode-of-action group, government price — these overrule the AI.
pub fn enrich_info(info: &mut Value, name: &str, tech: &str, crop_id: &str, lang: &str) -> (Vec<Value>, Value, bool, Value) {
    let itech = info["technical"].as_str().unwrap_or("").to_string();
    let tech_text = [itech.as_str(), tech].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(" + ");
    /* what the label says wins over what the AI found; if they disagree the farmer is told */
    let label_acts = agri::detect_actives(tech);
    let ai_acts = agri::detect_actives(&itech);
    let mismatch = !label_acts.is_empty() && !ai_acts.is_empty() && !label_acts.iter().any(|a| ai_acts.iter().any(|b| b.n == a.n));
    let acts: Vec<Found> = if !label_acts.is_empty() {
        label_acts
    } else if !ai_acts.is_empty() {
        ai_acts.clone()
    } else {
        agri::detect_actives(name)
    };
    let legal = agri::legal_check(if tech_text.is_empty() { name } else { &tech_text }, crop_id, lang);
    let fert = (info["kind"] == "fertilizer" || (acts.is_empty() && agri::looks_fertilizer(&format!("{} {}", name, tech_text))))
        && !acts.iter().any(|a| a.sys == "IRAC" || a.sys == "HRAC");
    if fert && info["kind"] != "fertilizer" {
        info["kind"] = json!("fertilizer");
    }
    if let Some(alts) = info["alternatives"].as_array_mut() {
        for a in alts.iter_mut() {
            let src = {
                let t = a["technical"].as_str().unwrap_or("");
                if t.is_empty() {
                    a["name"].as_str().unwrap_or("").to_string()
                } else {
                    t.to_string()
                }
            };
            let groups: Vec<String> =
                agri::detect_actives(&src).iter().filter(|y| !y.group.is_empty()).map(|y| format!("{} {}", y.sys, y.group)).collect();
            a["groups"] = json!(groups);
        }
    }
    /* the government price is decided from what the farmer typed / the label says, so a wrong AI answer cannot hide it */
    let asked = format!("{} {}", name, tech);
    let asked_pest = agri::detect_actives(&asked).iter().any(agri::is_pest_active);
    let mut govt = if !asked_pest { agri::govt_price(&asked, lang) } else { None };
    if govt.is_none() && fert {
        govt = agri::govt_price(&format!("{} {} {}", name, tech_text, info["product_en"].as_str().unwrap_or("")), lang);
    }
    if govt.is_some() && info["kind"] != "fertilizer" && !asked_pest && ai_acts.is_empty() {
        info["kind"] = json!("fertilizer");
    }
    let actives = acts.iter().map(|a| json!({"name": a.n, "pct": agri::pct_json(a.pct), "moa": if a.group.is_empty() { Value::Null } else { json!({"system": a.sys, "group": a.group, "name": a.gname}) }})).collect();
    (actives, legal, mismatch, govt.unwrap_or(Value::Null))
}

async fn info(qm: &HashMap<String, String>) -> Response<Body> {
    let a = app();
    let name = qclean(q(qm, "q"), 120);
    let tech = qclean(q(qm, "tech"), 160);
    let crop_id: String = q(qm, "crop").chars().filter(|c| c.is_ascii_lowercase()).take(20).collect();
    let crop_name = qclean(q(qm, "cropn"), 60);
    let lang = {
        let l = q(qm, "lang");
        if lang_name(l).is_some() {
            l.to_string()
        } else {
            "mr".to_string()
        }
    };
    if util::js_len(&name) < 2 && util::js_len(&tech) < 2 {
        return util::json(400, &json!({"error": "bad_request", "code": "bad_request"}), None);
    }
    let today = util::ist_today();
    let ck = format!("{}|{}|{}|{}", name.to_lowercase(), tech.to_lowercase(), crop_id, lang);
    const CACHED: &str = "public, max-age=0, s-maxage=43200, stale-while-revalidate=86400";
    if let Some(hit) = a.input.info.get(&ck, 12 * 3_600_000) {
        let mut o = Map::new();
        o.insert("cached".into(), json!(true));
        if let Value::Object(m) = hit {
            o.extend(m);
        }
        return util::json(200, &Value::Object(o), Some(CACHED));
    }
    let lname = lang_name(&lang).unwrap();
    let system = format!("You are an Indian agricultural input expert (agronomist and plant-protection officer) helping a small farmer. Today is {}. Use Google Search and prefer official sources: \
CIB&RC \"Major uses of pesticides\" (ppqs.gov.in), the product label / leaflet on the manufacturer's website, ICAR and state agricultural universities, Department of Fertilizers (fert.nic.in), PIB. \
Never invent doses, waiting periods, registration status or prices. If a value is not stated in a reliable source, leave it empty \"\". Doses per acre, and per 15-litre pump for sprays. \
PHI = days between the last spray and harvest. Write every text value in {}; keep product names, technical names and units in English letters.", today, lname);
    let prompt = format!("TASK: INPUT_INFO\nPRODUCT: {}\nTECHNICAL (from the label, may be empty): {}\nCROP: {}\n\
Identify this product (if the name is only a technical name, describe that technical as sold in India). Tell the farmer everything important about it, then the best alternatives.\n\
Reply ONLY with JSON:\n{{\"found\":true,\"kind\":\"pesticide|fertilizer|bio|pgr|other\",\"product\":\"\",\"product_en\":\"<brand name in English letters>\",\"company\":\"\",\"technical\":\"<technical with % and formulation, in English, e.g. Chlorantraniliprole 18.5% SC>\",\
\"category\":\"insecticide|fungicide|herbicide|acaricide|nematicide|bactericide|pgr|bio-pesticide|fertilizer|bio-fertilizer|micronutrient|other\",\"formulation\":\"\",\"toxicity\":\"red|yellow|blue|green or empty\",\
\"summary\":\"<3 short lines: what it is and what it is used for>\",\"how_it_works\":\"<systemic or contact, how it works, 2 lines>\",\
\"for_my_crop\":{{\"approved\":true,\"pests\":[\"\"],\"dose_per_acre\":\"\",\"dose_per_pump\":\"\",\"water_per_acre\":\"\",\"phi_days\":\"\",\"max_sprays\":\"\",\"interval_days\":\"\",\"stage\":\"\",\"source\":\"<where this dose comes from>\"}},\
\"targets\":[{{\"crop\":\"\",\"pests\":[\"\"],\"dose_per_acre\":\"\",\"phi_days\":\"\"}}],\"how_to_use\":[\"\"],\"best_time\":\"\",\"dont_mix\":[\"\"],\"compatible\":[\"\"],\
\"safety\":[\"\"],\"first_aid\":\"\",\"antidote\":\"\",\"bees_fish\":\"\",\"storage\":\"\",\"genuine_check\":[\"\"],\"same_ingredient_brands\":[{{\"brand\":\"\",\"company\":\"\"}}],\
\"alternatives\":[{{\"name\":\"\",\"technical\":\"\",\"why\":\"\"}}],\"organic_options\":[{{\"name\":\"\",\"dose\":\"\",\"why\":\"\"}}],\
\"fertilizer\":{{\"npk\":\"\",\"nutrients\":[{{\"name\":\"\",\"pct\":\"\"}}],\"type\":\"straight|complex|water-soluble|micronutrient|organic|bio|nano\",\"how_to_use\":[\"\"],\"dose_for_crop\":\"\",\"dont_mix\":[\"\"]}},\
\"best_choice\":\"<what is best for this farmer and why, 2-3 lines>\",\"warnings\":[\"\"]}}\n\
Rules: \"for_my_crop\" only for the CROP above (\"approved\": false if this crop is not on the approved label, null if no crop or unknown). \"targets\": up to 6 crops from the label. \
\"alternatives\": 3 to 5 products with a DIFFERENT mode of action (for rotation) or a safer / better option for the same problem. \"same_ingredient_brands\": up to 6 other brands with the same technical and strength sold in India. \
\"organic_options\": 2 to 4 organic or biological options with dose. For a fertilizer fill \"fertilizer\" and leave the pesticide-only fields empty. If you cannot identify the product, set \"found\": false and say so in \"summary\".",
        name, if tech.is_empty() { "-" } else { &tech }, if crop_name.is_empty() { "not given" } else { &crop_name });
    let mut out: Option<Value> = None;
    let mut grounded = false;
    let mut sources: Vec<(String, String)> = vec![];
    let mut note = String::new();
    match ai::gemini_search(&system, &prompt).await {
        Ok(r) => {
            out = ai::extract_json(&r.text);
            sources = r.sources;
            grounded = !sources.is_empty();
            if out.is_none() {
                eprintln!("[ankurit] input info live search failed: bad_json");
                note = "search_failed".into();
            }
        }
        Err(e) => {
            eprintln!("[ankurit] input info live search failed: {}", e.msg);
            note = if e.code == "no_gemini" {
                "no_gemini".into()
            } else if e.search_refused {
                "search_off".into()
            } else {
                "search_failed".into()
            };
        }
    }
    if out.is_none() {
        out = ai::plain_ai(&system.replace("Use Google Search and prefer", "Use your best knowledge of"), &prompt)
            .await
            .ok()
            .and_then(|t| ai::extract_json(&t));
    }
    let mut info = clean_info(out.as_ref().unwrap_or(&json!({"found": false})));
    let (actives, legal, mismatch, govt) = enrich_info(&mut info, &name, &tech, &crop_id, &lang);
    static HTTP: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"^https?://"));
    let srcs: Vec<Value> = sources.iter().filter(|(u, _)| HTTP.is_match(u)).take(12).map(|(u, t)| json!({"url": u, "title": t})).collect();
    let data = json!({"date": today, "ai": out.is_some(), "grounded": grounded, "note": if out.is_some() { note } else { "ai_failed".into() }, "info": info, "actives": actives, "legal": legal, "govt": govt, "mismatch": mismatch, "sources": srcs});
    if out.is_none() && data["actives"].as_array().map(|l| l.is_empty()).unwrap_or(true) && govt.is_null() {
        return util::json(502, &json!({"error": "ai_failed", "code": "ai_failed"}), None);
    }
    if out.is_some() && grounded {
        a.input.info.set(&ck, data.clone());
    }
    util::json(200, &data, Some(if grounded { CACHED } else { "no-store" }))
}

async fn prices(qm: &HashMap<String, String>) -> Response<Body> {
    let a = app();
    let name = qclean(q(qm, "q"), 120);
    let tech = qclean(q(qm, "tech"), 160);
    let kind = if q(qm, "kind") == "fertilizer" { "fertilizer" } else { "pesticide" };
    if util::js_len(&name) < 2 && util::js_len(&tech) < 2 {
        return util::json(400, &json!({"error": "bad_request", "code": "bad_request"}), None);
    }
    let ck = format!("{}|{}|{}", name.to_lowercase(), tech.to_lowercase(), kind);
    const CACHED: &str = "public, max-age=0, s-maxage=21600, stale-while-revalidate=43200";
    if let Some(hit) = a.prices.cache.get(&ck, 6 * 3_600_000) {
        let mut o = Map::new();
        o.insert("cached".into(), json!(true));
        if let Value::Object(m) = hit {
            o.extend(m);
        }
        return util::json(200, &Value::Object(o), Some(CACHED));
    }
    let has_gemini = !a.cfg.gemini_keys.is_empty();
    let mut r = crate::prices::find_prices(&name, &tech, kind, has_gemini, a.cfg.price_search_ms).await;
    if !has_gemini && r["note"].as_str().map(|n| n.is_empty()).unwrap_or(true) {
        r["note"] = json!("no_gemini");
    }
    let has_rows = r["rows"].as_array().map(|l| !l.is_empty()).unwrap_or(false);
    if has_rows {
        a.prices.cache.set(&ck, r.clone());
    }
    util::json(200, &r, Some(if has_rows { CACHED } else { "no-store" }))
}

/// Checks that need the request headers (only this app's pages may start a check; per-phone limits). None = go ahead.
pub fn precheck(h: &HeaderMap, remote: Option<SocketAddr>, qm: &HashMap<String, String>) -> Option<Response<Body>> {
    let a = app();
    /* only this app's own pages may start a check (browsers send Sec-Fetch-Site) */
    if util::header(h, "sec-fetch-site") == "cross-site" || !util::origin_ok(h, &a.cfg.allowed_origins) {
        return Some(util::json(403, &json!({"code": "forbidden"}), None));
    }
    let is_prices = q(qm, "mode") == "prices";
    let (lp, li) = a.cfg.limit(if is_prices { "prices" } else { "check" });
    if !a.rl.limit_ok(h, remote, if is_prices { "inprice" } else { "ininfo" }, lp, li) {
        return Some(util::json(429, &json!({"error": "rate_limited", "code": "rate_limited"}), None));
    }
    None
}

pub async fn handle(qm: HashMap<String, String>) -> Response<Body> {
    if q(&qm, "mode") == "prices" {
        prices(&qm).await
    } else {
        info(&qm).await
    }
}
