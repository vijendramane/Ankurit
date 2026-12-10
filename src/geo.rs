//! LOCATION NAMES — GPS → village / town, taluka, district, state, and place search.
//! OpenStreetMap Nominatim (free, max 1 request per second) with BigDataCloud / Open-Meteo as backups. Results are cached.

use crate::app;
use crate::util::{self, js_slice, js_string_opt, parse_float, q, to_fixed, TtlCache};
use crate::weather::get_json as get_json_ua;
use axum::body::Body;
use axum::http::Response;
use futures_util::future::{BoxFuture, FutureExt, Shared};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

const GEO_UA: &str = "Ankurit-farm-app/4.1 (self-hosted farmer advisory app)";
type NomiFut = Shared<BoxFuture<'static, Result<Value, String>>>;

pub struct GeoState {
    cache: TtlCache<Value>,
    last: tokio::sync::Mutex<u64>,
    depth: AtomicUsize,
    inflight: Mutex<HashMap<String, NomiFut>>,
}
impl Default for GeoState {
    fn default() -> Self {
        GeoState { cache: TtlCache::new(3000), last: tokio::sync::Mutex::new(0), depth: AtomicUsize::new(0), inflight: Mutex::new(HashMap::new()) }
    }
}

/// One request at a time, at least 1.1 s apart; identical requests share one answer; a long queue fails fast.
fn nomi(pathq: String) -> NomiFut {
    let g = &app().geo;
    let mut inf = g.inflight.lock().unwrap();
    if let Some(f) = inf.get(&pathq) {
        return f.clone();
    }
    if g.depth.load(Ordering::SeqCst) >= 4 {
        return futures_util::future::ready(Err("geo queue full".to_string())).boxed().shared();
    }
    g.depth.fetch_add(1, Ordering::SeqCst);
    let key = pathq.clone();
    let map_key = pathq.clone();
    let fut: NomiFut = async move {
        let a = app();
        let res = async {
            let mut last = a.geo.last.lock().await;
            let wait = 1100i64 - (util::now_ms() as i64 - *last as i64);
            if wait > 0 {
                tokio::time::sleep(Duration::from_millis(wait as u64)).await;
            }
            *last = util::now_ms();
            let r = a
                .net
                .client
                .get(format!("{}{}", a.cfg.nominatim_base, pathq))
                .header("user-agent", GEO_UA)
                .header("accept", "application/json")
                .timeout(Duration::from_secs(9))
                .send()
                .await
                .map_err(|e| crate::net::err_text(&e))?;
            if !r.status().is_success() {
                return Err(format!("HTTP {}", r.status().as_u16()));
            }
            let b = r.bytes().await.map_err(|e| crate::net::err_text(&e))?;
            serde_json::from_slice::<Value>(&b).map_err(|_| "Unexpected token in JSON".to_string())
        }
        .await;
        a.geo.depth.fetch_sub(1, Ordering::SeqCst);
        a.geo.inflight.lock().unwrap().remove(&key);
        res
    }
    .boxed()
    .shared();
    inf.insert(map_key, fut.clone());
    drop(inf);
    tokio::spawn(fut.clone());
    fut
}

fn first_truthy(a: &Value, keys: &[&str]) -> String {
    for k in keys {
        let v = js_string_opt(a.get(*k));
        if !v.is_empty() && util::truthy(a.get(*k)) {
            return v;
        }
    }
    String::new()
}
pub fn pick_place(a: Option<&Value>) -> Value {
    static DIST: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"\s+(District|district|जिल्हा|ज़िला|जिला)$"));
    let empty = json!({});
    let a = a.filter(|x| util::truthy(Some(x))).unwrap_or(&empty);
    json!({
        "place": first_truthy(a, &["village", "hamlet", "town", "city", "suburb", "neighbourhood", "municipality", "locality", "county"]),
        "taluka": first_truthy(a, &["subdistrict", "county", "municipality"]),
        "district": DIST.replace(&first_truthy(a, &["state_district", "district", "county"]), "").trim().to_string(),
        "state": first_truthy(a, &["state", "region"]),
        "pin": first_truthy(a, &["postcode"]),
    })
}

async fn reverse_geo(lat: f64, lon: f64, lang: &str) -> Result<Value, String> {
    let a = app();
    let key = format!("{},{},{}", to_fixed(lat, 4), to_fixed(lon, 4), lang);
    if let Some((_, v)) = a.geo.cache.get_any(&key) {
        return Ok(v);
    }
    let (la, lo) = (util::js_num_str(lat), util::js_num_str(lon));
    let out = match nomi(format!("/reverse?format=jsonv2&addressdetails=1&zoom=16&accept-language=en&lat={}&lon={}", la, lo)).await {
        Ok(en) => {
            let e = pick_place(en.get("address"));
            let mut local = e.clone();
            if lang != "en" {
                if let Ok(lo2) =
                    nomi(format!("/reverse?format=jsonv2&addressdetails=1&zoom=16&accept-language={},en&lat={}&lon={}", lang, la, lo)).await
                {
                    local = pick_place(lo2.get("address"));
                }
            }
            json!({"en": e, "local": local, "source": "OpenStreetMap"})
        }
        Err(_) => {
            let j =
                get_json_ua(&format!("{}/data/reverse-geocode-client?latitude={}&longitude={}&localityLanguage=en", a.cfg.bdc_base, la, lo)).await?;
            let adm: Vec<Value> = j.pointer("/localityInfo/administrative").and_then(|x| x.as_array()).cloned().unwrap_or_default();
            let lvl = |n: i64| {
                adm.iter()
                    .find(|x| x.get("adminLevel").and_then(|v| v.as_i64()) == Some(n) && x.get("adminLevel").map(|v| v.is_number()).unwrap_or(false))
                    .map(|x| js_string_opt(x.get("name")))
                    .unwrap_or_default()
            };
            static DIST: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"(?i)\s+district$"));
            let place = first_truthy(&j, &["locality", "city"]);
            let e = json!({"place": place, "taluka": lvl(6), "district": DIST.replace(&lvl(5), "").to_string(), "state": first_truthy(&j, &["principalSubdivision"]), "pin": first_truthy(&j, &["postcode"])});
            json!({"en": e, "local": e, "source": "BigDataCloud"})
        }
    };
    a.geo.cache.set(&key, out.clone());
    Ok(out)
}

fn lang_of(qm: &HashMap<String, String>) -> String {
    let l: String = {
        let v = q(qm, "lang");
        if v.is_empty() {
            "en"
        } else {
            v
        }
    }
    .chars()
    .filter(|c| c.is_ascii_lowercase())
    .take(2)
    .collect();
    if l.is_empty() {
        "en".into()
    } else {
        l
    }
}

pub async fn handle_rev(qm: &HashMap<String, String>) -> Response<Body> {
    let (lat, lon) = (parse_float(q(qm, "lat")), parse_float(q(qm, "lon")));
    let lang = lang_of(qm);
    if lat.is_nan() || lon.is_nan() || lat.abs() > 90.0 || lon.abs() > 180.0 {
        return util::json(400, &json!({"error": "bad_location"}), None);
    }
    match reverse_geo(lat, lon, &lang).await {
        Ok(v) => util::json(200, &v, Some("public, max-age=86400")),
        Err(e) => {
            eprintln!("[ankurit] reverse geocode failed: {}", e);
            util::json(502, &json!({"error": "not_found"}), None)
        }
    }
}

pub async fn handle_search(qm: &HashMap<String, String>) -> Response<Body> {
    let a = app();
    let qs = js_slice(q(qm, "q").trim(), 80);
    let lang = lang_of(qm);
    if util::js_len(&qs) < 2 {
        return util::json(200, &json!({"results": []}), None);
    }
    let key = format!("s|{}|{}", qs.to_lowercase(), lang);
    if let Some((_, v)) = a.geo.cache.get_any(&key) {
        return util::json(200, &v, Some("public, max-age=86400"));
    }
    let first =
        nomi(format!("/search?format=jsonv2&addressdetails=1&limit=8&countrycodes=in&accept-language={},en&q={}", lang, util::enc_component(&qs)))
            .await;
    let e1 = match first {
        Ok(j) => {
            let list = j.as_array().cloned().unwrap_or_default();
            let results: Vec<Value> = list.iter().map(|r| {
                let p = pick_place(r.get("address"));
                let dn = js_string_opt(r.get("display_name"));
                let name = { let pl = p["place"].as_str().unwrap_or("").to_string(); if pl.is_empty() { dn.split(',').next().unwrap_or("").to_string() } else { pl } };
                json!({"lat": util::num(util::js_num(r.get("lat"))), "lon": util::num(util::js_num(r.get("lon"))), "name": name, "taluka": p["taluka"], "district": p["district"], "state": p["state"], "label": dn.split(',').take(4).collect::<Vec<_>>().join(",")})
            }).collect();
            let out = json!({"results": results});
            a.geo.cache.set(&key, out.clone());
            return util::json(200, &out, Some("public, max-age=86400"));
        }
        Err(e) => e,
    };
    /* backup: Open-Meteo place search (also free, no key) */
    let url = format!("{}/v1/search?count=8&language={}&format=json&countryCode=IN&name={}", a.cfg.geocode_base, lang, util::enc_component(&qs));
    match get_json_ua(&url).await {
        Ok(j) => {
            static DIST: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"(?i)\s+district$"));
            let results: Vec<Value> = j.get("results").and_then(|r| r.as_array()).map(|l| l.iter().map(|r| {
                let parts: Vec<String> = ["name", "admin3", "admin2", "admin1"].iter().map(|k| js_string_opt(r.get(*k))).filter(|s| !s.is_empty() && util::truthy(Some(&json!(s)))).collect();
                json!({"lat": r.get("latitude").cloned().unwrap_or(Value::Null), "lon": r.get("longitude").cloned().unwrap_or(Value::Null), "name": r.get("name").cloned().unwrap_or(Value::Null),
                    "taluka": first_truthy(r, &["admin3"]), "district": DIST.replace(&js_string_opt(r.get("admin2")), "").to_string(), "state": first_truthy(r, &["admin1"]), "label": parts.join(", ")})
            }).collect()).unwrap_or_default();
            let n = results.len();
            let out = json!({"results": results, "source": "open-meteo"});
            if n > 0 {
                a.geo.cache.set(&key, out.clone());
            }
            util::json(200, &out, Some(if n > 0 { "public, max-age=86400" } else { "no-store" }))
        }
        Err(e2) => {
            eprintln!("[ankurit] place search failed: {} / {}", e1, e2);
            util::json(502, &json!({"results": [], "error": "search_failed"}), None)
        }
    }
}
