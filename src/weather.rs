//! WEATHER — Open-Meteo (free, no key). /api/weather?lat=..&lon=..  or  ?q=District,State

use crate::app;
use crate::util::{self, js_slice, num, parse_float, q, TtlCache};
use axum::body::Body;
use axum::http::Response;
use serde_json::{json, Value};
use std::collections::HashMap;

pub struct WeatherState {
    pub wx: TtlCache<Value>,
    pub geo: TtlCache<Option<(f64, f64, Value)>>,
}
impl Default for WeatherState {
    fn default() -> Self {
        WeatherState { wx: TtlCache::new(500), geo: TtlCache::new(3000) }
    }
}

pub const UA: &str = "Mozilla/5.0 (compatible; AnkuritNews/2.0; +https://github.com/)";
/// Same request headers the news reader uses.
pub async fn get_text(url: &str) -> Result<String, String> {
    crate::net::get_text(
        url,
        &[
            ("user-agent", UA),
            ("accept", "application/rss+xml, application/xml, application/json, text/html;q=0.9, */*;q=0.5"),
            ("accept-language", "mr-IN,hi-IN;q=0.9,en-IN;q=0.8"),
        ],
        9000,
        None,
    )
    .await
}
pub async fn get_json(url: &str) -> Result<Value, String> {
    let t = get_text(url).await?;
    serde_json::from_str(&t).map_err(|_| "Unexpected token in JSON".to_string())
}

async fn geocode(qs: &str) -> Option<(f64, f64, Value)> {
    let a = app();
    let key = qs.to_lowercase();
    if let Some((_, v)) = a.weather.geo.get_any(&key) {
        return v;
    }
    let parts: Vec<&str> = qs.split(',').map(|x| x.trim()).filter(|x| !x.is_empty()).collect();
    let name = parts.first().copied().unwrap_or("");
    let state = parts.get(1).map(|s| s.to_lowercase()).unwrap_or_default();
    let url = format!("{}/v1/search?count=10&language=en&format=json&countryCode=IN&name={}", a.cfg.geocode_base, util::enc_component(name));
    let j = get_json(&url).await.ok()?;
    let mut list: Vec<Value> = j.get("results").and_then(|r| r.as_array()).cloned().unwrap_or_default();
    if !state.is_empty() {
        let m: Vec<Value> = list.iter().filter(|r| util::js_string_opt(r.get("admin1")).to_lowercase() == state).cloned().collect();
        if !m.is_empty() {
            list = m;
        }
    }
    let r = list.first().map(|x| {
        (
            x.get("latitude").and_then(|v| v.as_f64()).unwrap_or(f64::NAN),
            x.get("longitude").and_then(|v| v.as_f64()).unwrap_or(f64::NAN),
            x.get("name").cloned().unwrap_or(Value::Null),
        )
    });
    a.weather.geo.set(&key, r.clone());
    r
}

pub async fn handle(qm: &HashMap<String, String>) -> Response<Body> {
    let a = app();
    let mut lat = parse_float(q(qm, "lat"));
    let mut lon = parse_float(q(qm, "lon"));
    let mut place: Value = Value::Null;
    let qs = js_slice(q(qm, "q"), 120);
    if (lat.is_nan() || lon.is_nan()) && !qs.is_empty() {
        if let Some((la, lo, name)) = geocode(&qs).await {
            lat = la;
            lon = lo;
            place = name;
        }
    }
    if lat.is_nan() || lon.is_nan() || lat.abs() > 90.0 || lon.abs() > 180.0 {
        return util::json(400, &json!({"error": "location_not_found"}), None);
    }
    let key = format!("v2|{},{}", util::to_fixed(lat, 2), util::to_fixed(lon, 2));
    let hit = a.weather.wx.get_any(&key);
    let with_place = |d: &Value, stale: bool| {
        let mut o = d.clone();
        o["place"] = place.clone();
        if stale {
            o["stale"] = json!(true);
        }
        o
    };
    if let Some((at, d)) = &hit {
        if util::now_ms().saturating_sub(*at) < 20 * 60000 {
            return util::json(200, &with_place(d, false), Some("public, max-age=300, s-maxage=900"));
        }
    }
    let url = format!("{}/v1/forecast?latitude={}&longitude={}&timezone=Asia%2FKolkata&forecast_days=7\
&current=temperature_2m,relative_humidity_2m,apparent_temperature,precipitation,weather_code,wind_speed_10m,wind_direction_10m,is_day\
&hourly=temperature_2m,precipitation_probability,precipitation,weather_code,wind_speed_10m,relative_humidity_2m,dew_point_2m,wind_gusts_10m,et0_fao_evapotranspiration\
&daily=weather_code,temperature_2m_max,temperature_2m_min,precipitation_sum,precipitation_probability_max,wind_speed_10m_max,uv_index_max,sunrise,sunset,et0_fao_evapotranspiration",
        a.cfg.weather_base, util::js_num_str(lat), util::js_num_str(lon));
    let res: Result<Value, String> = async {
        let j = get_json(&url).await?;
        if !util::truthy(j.get("current")) || !util::truthy(j.get("daily")) { return Err("bad weather data".to_string()); }
        Ok(json!({"lat": num(lat), "lon": num(lon), "at": util::now_ms(), "current": j["current"], "hourly": j.get("hourly").cloned().unwrap_or(Value::Null), "daily": j["daily"]}))
    }.await;
    match res {
        Ok(d) => {
            a.weather.wx.set(&key, d.clone());
            util::json(200, &with_place(&d, false), Some("public, max-age=300, s-maxage=900"))
        }
        Err(e) => {
            eprintln!("[ankurit] weather failed: {}", e);
            if let Some((_, d)) = &hit {
                return util::json(200, &with_place(d, true), None);
            }
            util::json(502, &json!({"error": "weather_unavailable"}), None)
        }
    }
}
