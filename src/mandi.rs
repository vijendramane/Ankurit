//! MARKET PRICES (बाजारभाव) — Agmarknet daily mandi prices via data.gov.in (free key: DATA_GOV_API_KEY).

use crate::app;
use crate::util::{self, js_round, js_slice, js_string, num, parse_float, q, TtlCache};
use crate::weather::{get_json, UA};
use axum::body::Body;
use axum::http::Response;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;
use std::time::Duration;
use unicode_normalization::UnicodeNormalization;

/// A calendar day (year, month, day) and a way of writing it the way data.gov.in expects.
type Ymd = (i64, u32, u32);
type DateFmt = fn(&Ymd) -> String;

const DG_TODAY: &str = "9ef84268-d588-465a-a308-a864a43d0070";
const DG_HIST: &str = "35985678-0d79-46b4-9ed6-6f13308a1d24";
pub const COMMODITY: &[(&str, &[&str])] = &[
    ("rice", &["Paddy(Dhan)(Common)", "Rice"]),
    ("wheat", &["Wheat"]),
    ("jowar", &["Jowar(Sorghum)"]),
    ("bajra", &["Bajra(Pearl Millet/Cumbu)"]),
    ("maize", &["Maize"]),
    ("ragi", &["Ragi (Finger Millet)"]),
    ("tur", &["Arhar (Tur/Red Gram)(Whole)"]),
    ("chana", &["Bengal Gram(Gram)(Whole)"]),
    ("moong", &["Green Gram (Moong)(Whole)"]),
    ("urad", &["Black Gram (Urd Beans)(Whole)"]),
    ("soybean", &["Soyabean"]),
    ("groundnut", &["Groundnut"]),
    ("mustard", &["Mustard"]),
    ("sunflower", &["Sunflower"]),
    ("cotton", &["Cotton"]),
    ("sugarcane", &["Sugarcane"]),
    ("turmeric", &["Turmeric"]),
    ("onion", &["Onion"]),
    ("tomato", &["Tomato"]),
    ("potato", &["Potato"]),
    ("brinjal", &["Brinjal"]),
    ("chilli", &["Green Chilli", "Dry Chillies"]),
    ("okra", &["Bhindi(Ladies Finger)"]),
    ("banana", &["Banana", "Banana - Green"]),
    ("pomegranate", &["Pomegranate"]),
    ("matki", &["Moath Dal"]),
    ("chavali", &["Cowpea(Lobia/Karamani)", "Cowpea (Veg)"]),
    ("kulith", &["Kulthi(Horse Gram)"]),
    ("masoor", &["Lentil (Masur)(Whole)"]),
    ("safflower", &["Safflower"]),
    ("sesame", &["Sesamum(Sesame,Gingelly,Til)"]),
    ("niger", &["Niger Seed (Ramtil)"]),
    ("linseed", &["Linseed"]),
    ("castor", &["Castor Seed"]),
    ("betel", &["Betal Leaves"]),
    ("arecanut", &["Arecanut(Betelnut/Supari)"]),
    ("garlic", &["Garlic"]),
    ("ginger", &["Ginger(Green)", "Ginger(Dry)"]),
    ("blackpepper", &["Black pepper"]),
    ("cabbage", &["Cabbage"]),
    ("cauliflower", &["Cauliflower"]),
    ("capsicum", &["Capsicum"]),
    ("cucumber", &["Cucumbar(Kheera)"]),
    ("bottlegourd", &["Bottle gourd"]),
    ("bittergourd", &["Bitter gourd"]),
    ("ridgegourd", &["Ridgeguard(Tori)"]),
    ("spongegourd", &["Sponge gourd"]),
    ("snakegourd", &["Snakeguard"]),
    ("pumpkin", &["Pumpkin"]),
    ("ivygourd", &["Little gourd (Kundru)"]),
    ("drumstick", &["Drumstick"]),
    ("clusterbean", &["Cluster beans"]),
    ("frenchbean", &["French Beans (Frasbean)"]),
    ("ghevada", &["Indian Beans (Seam)"]),
    ("peas", &["Green Peas", "Peas Wet"]),
    ("carrot", &["Carrot"]),
    ("radish", &["Raddish"]),
    ("beetroot", &["Beetroot"]),
    ("sweetpotato", &["Sweet Potato"]),
    ("colocasia", &["Colacasia"]),
    ("suran", &["Elephant Yam (Suran)"]),
    ("methi", &["Methi(Leaves)"]),
    ("palak", &["Spinach"]),
    ("kothimbir", &["Coriander(Leaves)"]),
    ("lalmath", &["Amaranthus"]),
    ("mint", &["Mint(Pudina)"]),
    ("curryleaf", &["Curry Leaf"]),
    ("mango", &["Mango", "Mango (Raw-Ripe)"]),
    ("lime", &["Lime", "Lemon"]),
    ("chiku", &["Chikoos(Sapota)"]),
    ("guava", &["Guava"]),
    ("custardapple", &["Custard Apple (Sharifa)"]),
    ("grapes", &["Grapes"]),
    ("orange", &["Orange"]),
    ("mosambi", &["Mousambi(Sweet Lime)"]),
    ("fig", &["Fig(Anjura/Anjeer)"]),
    ("coconut", &["Coconut"]),
    ("jackfruit", &["Jack Fruit"]),
    ("ber", &["Ber(Zizyphus/Borehannu)"]),
    ("amla", &["Amla(Nelli Kai)"]),
    ("tamarind", &["Tamarind Fruit"]),
    ("watermelon", &["Water Melon"]),
    ("muskmelon", &["Karbuja(Musk Melon)"]),
    ("marigold", &["Marigold(Calcutta)", "Marigold(loose)"]),
    ("rose", &["Rose(Loose))"]),
    ("shevanti", &["Chrysanthemum(Loose)"]),
    ("tuberose", &["Tube Rose(Loose)"]),
    ("mogra", &["Jasmine"]),
    ("aster", &["Aster"]),
];
fn commodity(crop: &str) -> Option<&'static [&'static str]> {
    COMMODITY.iter().find(|(k, _)| *k == crop).map(|(_, v)| *v)
}
const NEIGHBOURS: &[(&str, &[&str])] = &[
    ("Maharashtra", &["Gujarat", "Madhya Pradesh", "Chhattisgarh", "Telangana", "Karnataka", "Goa"]),
    ("Gujarat", &["Maharashtra", "Madhya Pradesh", "Rajasthan"]),
    ("Madhya Pradesh", &["Maharashtra", "Gujarat", "Rajasthan", "Uttar Pradesh", "Chhattisgarh"]),
    ("Karnataka", &["Maharashtra", "Goa", "Telangana", "Andhra Pradesh", "Tamil Nadu", "Kerala"]),
    ("Telangana", &["Maharashtra", "Karnataka", "Andhra Pradesh", "Chhattisgarh"]),
    ("Goa", &["Maharashtra", "Karnataka"]),
    ("Chhattisgarh", &["Maharashtra", "Madhya Pradesh", "Telangana", "Odisha", "Jharkhand", "Uttar Pradesh", "Andhra Pradesh"]),
    ("Rajasthan", &["Gujarat", "Madhya Pradesh", "Uttar Pradesh", "Haryana", "Punjab"]),
    ("Andhra Pradesh", &["Telangana", "Karnataka", "Tamil Nadu", "Odisha", "Chhattisgarh"]),
    ("Tamil Nadu", &["Karnataka", "Kerala", "Andhra Pradesh"]),
    ("Kerala", &["Karnataka", "Tamil Nadu"]),
    ("Uttar Pradesh", &["Madhya Pradesh", "Rajasthan", "Haryana", "Bihar", "Uttarakhand", "Chhattisgarh", "Jharkhand", "Delhi"]),
    ("Punjab", &["Haryana", "Rajasthan", "Himachal Pradesh"]),
    ("Haryana", &["Punjab", "Rajasthan", "Uttar Pradesh", "Delhi", "Himachal Pradesh"]),
    ("Bihar", &["Uttar Pradesh", "Jharkhand", "West Bengal"]),
    ("Odisha", &["Chhattisgarh", "Andhra Pradesh", "Jharkhand", "West Bengal"]),
    ("West Bengal", &["Odisha", "Jharkhand", "Bihar"]),
    ("Jharkhand", &["Bihar", "West Bengal", "Odisha", "Chhattisgarh", "Uttar Pradesh"]),
];
fn state_names(st: &str) -> Vec<String> {
    match st {
        "Chhattisgarh" => vec!["Chhattisgarh".into(), "Chattisgarh".into()],
        "Uttarakhand" => vec!["Uttarakhand".into(), "Uttrakhand".into()],
        "Puducherry" => vec!["Puducherry".into(), "Pondicherry".into()],
        "Odisha" => vec!["Odisha".into(), "Orissa".into()],
        _ => vec![st.to_string()],
    }
}

#[derive(Clone, Debug)]
pub struct Rec {
    state: Value,
    district: Value,
    market: String,
    variety: Value,
    grade: Value,
    date: String,
    min: f64,
    max: f64,
    modal: f64,
}

#[derive(Clone)]
pub struct Base {
    at: u64,
    commodity: Option<String>,
    recs: Vec<Rec>,
    hist: Vec<Rec>,
}

pub struct MandiState {
    base: TtlCache<Base>,
    place: TtlCache<Vec<Value>>,
    dist: TtlCache<Option<(f64, f64)>>,
    mkt: TtlCache<Option<Value>>,
}
impl Default for MandiState {
    fn default() -> Self {
        MandiState { base: TtlCache::new(400), place: TtlCache::new(5000), dist: TtlCache::new(3000), mkt: TtlCache::new(8000) }
    }
}

fn dmy2iso(s: &str) -> String {
    static A: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"^(\d{1,2})[/-](\d{1,2})[/-](\d{4})"));
    static B: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"^(\d{4})-(\d{2})-(\d{2})"));
    if let Some(m) = A.captures(s) {
        return format!("{}-{:0>2}-{:0>2}", &m[3], &m[2], &m[1]);
    }
    B.find(s).map(|m| m.as_str().to_string()).unwrap_or_default()
}
pub fn km_between(a: (f64, f64), b: (f64, f64)) -> f64 {
    let (r_e, r) = (6371.0, std::f64::consts::PI / 180.0);
    let (dla, dlo) = ((b.0 - a.0) * r, (b.1 - a.1) * r);
    let x = (dla / 2.0).sin().powi(2) + (a.0 * r).cos() * (b.0 * r).cos() * (dlo / 2.0).sin().powi(2);
    2.0 * r_e * x.sqrt().asin()
}

struct DgErr {
    status: u16,
}
async fn dg_get(resource: &str, filters: &[(&str, &str)], limit: usize) -> Result<Vec<Value>, DgErr> {
    let a = app();
    let mut u = format!("{}/resource/{}?api-key={}&format=json&limit={}", a.cfg.dg_base, resource, util::enc_component(&a.cfg.dg_key), limit);
    for (k, v) in filters {
        u.push_str(&format!("&filters[{}]={}", util::enc_component(k), util::enc_component(v)));
    }
    let r = a
        .net
        .client
        .get(&u)
        .header("user-agent", UA)
        .header("accept", "application/json")
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .map_err(|_| DgErr { status: 0 })?;
    let status = r.status().as_u16();
    let ok = r.status().is_success();
    let txt = r.text().await.map_err(|_| DgErr { status: 0 })?;
    let j: Value = serde_json::from_str(&txt).unwrap_or(json!({}));
    if !ok {
        eprintln!("[ankurit] data.gov.in HTTP {} {}", status, {
            let m = util::gs(&j, "message");
            if m.is_empty() {
                js_slice(&txt, 120)
            } else {
                m
            }
        });
        return Err(DgErr { status });
    }
    Ok(j.get("records").and_then(|r| r.as_array()).cloned().unwrap_or_default())
}
fn norm_rec(x: &Value) -> Rec {
    let g = |keys: &[&str]| -> Value {
        for k in keys {
            if let Some(v) = x.get(*k) {
                if !v.is_null() && v != &json!("") {
                    return v.clone();
                }
            }
        }
        json!("")
    };
    let n = |keys: &[&str]| -> f64 {
        let f = util::js_num(Some(&g(keys)));
        if f.is_nan() || f == 0.0 {
            0.0
        } else {
            f
        }
    };
    Rec {
        state: g(&["state", "State"]),
        district: g(&["district", "District"]),
        market: js_string(&g(&["market", "Market"])).trim().to_string(),
        variety: g(&["variety", "Variety"]),
        grade: g(&["grade", "Grade"]),
        date: dmy2iso(&js_string(&g(&["arrival_date", "Arrival_Date"]))),
        min: n(&["min_price", "Min_Price"]),
        max: n(&["max_price", "Max_Price"]),
        modal: n(&["modal_price", "Modal_Price"]),
    }
}

pub fn nk(s: &str) -> String {
    s.to_lowercase().nfkd().filter(|c| c.is_ascii_lowercase()).collect()
}
fn nkv(v: Option<&Value>) -> String {
    nk(&util::js_string_opt(v))
}
fn same_name(a: &str, b: &str) -> bool {
    let (a, b) = (nk(a), nk(b));
    if a.is_empty() || b.is_empty() {
        return false;
    }
    a == b || a.starts_with(&b) || b.starts_with(&a) || (a.len() > 4 && b.len() > 4 && a[..5] == b[..5])
}
fn same_v(v: Option<&Value>, b: &str) -> bool {
    same_name(&util::js_string_opt(v), b)
}
fn latlon(r: &Value) -> (f64, f64) {
    (r.get("latitude").and_then(|x| x.as_f64()).unwrap_or(f64::NAN), r.get("longitude").and_then(|x| x.as_f64()).unwrap_or(f64::NAN))
}

async fn place_search(name: &str) -> Vec<Value> {
    let a = app();
    let key = nk(name);
    if key.is_empty() {
        return vec![];
    }
    if let Some((_, v)) = a.mandi.place.get_any(&key) {
        return v;
    }
    let list = match get_json(&format!(
        "{}/v1/search?count=10&language=en&format=json&countryCode=IN&name={}",
        a.cfg.geocode_base,
        util::enc_component(name)
    ))
    .await
    {
        Ok(j) => j.get("results").and_then(|r| r.as_array()).cloned().unwrap_or_default(),
        Err(_) => vec![],
    };
    a.mandi.place.set(&key, list.clone());
    list
}
async fn district_point(district: &str, state: &str) -> Option<(f64, f64)> {
    let a = app();
    let key = format!("{}|{}", nk(district), nk(state));
    if let Some((_, v)) = a.mandi.dist.get_any(&key) {
        return v;
    }
    let list = place_search(district).await;
    let in_state: Vec<&Value> = list.iter().filter(|r| same_v(r.get("admin1"), state)).collect();
    let best = in_state.iter().find(|r| same_v(r.get("admin2"), district) || same_v(r.get("name"), district)).or(in_state.first()).copied();
    let p = best.map(latlon);
    a.mandi.dist.set(&key, p);
    p
}
/// A mandi's position: its own town when it matches the right district, otherwise the district centre (approximate).
async fn market_point(market: &str, district: &str, state: &str) -> Option<Value> {
    let a = app();
    let key = format!("{}|{}|{}", nk(market), nk(district), nk(state));
    if let Some((_, v)) = a.mandi.mkt.get_any(&key) {
        return v;
    }
    static PAR: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"\(([^)]+)\)"));
    static PARS: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"\(.*?\)"));
    static WORDS: LazyLock<regex::Regex> = LazyLock::new(|| {
        util::re(
            r"(?i)(?-u:\b)(APMC|A\.?P\.?M\.?C\.?|Market|Yard|Mandi|Main|Sub|Krushi|Utpanna|Bazar|Samiti|F\s*&\s*V|Veg|Fruit|Fruits|Vegetable|Onion|Cotton|Grain|Kanda|New|Old)(?-u:\b)",
        )
    });
    static NONAL: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"[^A-Za-z\s.-]"));
    static WS: LazyLock<regex::Regex> = LazyLock::new(|| util::re(r"\s+"));
    let hq = district_point(district, state).await;
    let mut cands: Vec<String> = Vec::new();
    if let Some(c) = PAR.captures(market) {
        cands.push(c[1].to_string());
    }
    cands.push(PARS.replace_all(market, " ").into_owned());
    let mut out: Option<Value> = None;
    for c0 in cands {
        let c = WORDS.replace_all(&c0, " ");
        let c = NONAL.replace_all(&c, " ");
        let c = WS.replace_all(&c, " ").trim().to_string();
        if util::js_len(&c) < 3 {
            continue;
        }
        let list: Vec<Value> = place_search(&c).await.into_iter().filter(|r| same_v(r.get("admin1"), state)).collect();
        let hit = list
            .iter()
            .find(|r| same_v(r.get("admin2"), district) || same_v(r.get("admin3"), district))
            .or_else(|| hq.and_then(|h| list.iter().find(|r| km_between(h, latlon(r)) < 75.0)));
        if let Some(h) = hit {
            let (la, lo) = latlon(h);
            let taluka = util::js_string_opt(h.get("admin3"));
            out = Some(json!({"lat": la, "lon": lo, "exact": true, "town": h.get("name").cloned().unwrap_or(Value::Null), "taluka": taluka}));
            break;
        }
    }
    if out.is_none() {
        if let Some((la, lo)) = hq {
            out = Some(json!({"lat": la, "lon": lo, "exact": false}));
        }
    }
    a.mandi.mkt.set(&key, out.clone());
    out
}

fn pad2(n: u32) -> String {
    format!("{:02}", n)
}
/// One state's prices for one crop: today + the last 7 days (cached 30 min).
async fn state_base(crop: &str, state: &str) -> Result<Base, ()> {
    let a = app();
    let key = format!("{}|{}", crop, state);
    if let Some(h) = a.mandi.base.get(&key, 30 * 60000) {
        return Ok(h);
    }
    let names = commodity(crop).unwrap_or(&[]);
    let mut recs: Vec<Rec> = vec![];
    let mut com = names.first().map(|s| s.to_string()).unwrap_or_default();
    let mut st_name = state.to_string();
    'outer: for sn in state_names(state) {
        for n in names {
            recs = match dg_get(DG_TODAY, &[("state.keyword", &sn), ("commodity", n)], 1000).await {
                Ok(l) => l.iter().map(norm_rec).collect(),
                Err(e) => {
                    if e.status == 401 || e.status == 403 {
                        return Err(());
                    }
                    vec![]
                }
            };
            if !recs.is_empty() {
                com = n.to_string();
                st_name = sn.clone();
                break 'outer;
            }
        }
    }
    /* history: "Variety-wise Daily Market Prices" — filter names are case-sensitive (State, Commodity, Arrival_Date) */
    let now = util::now_ms();
    let days: Vec<(i64, u32, u32)> = (1..=8)
        .map(|i| {
            let (y, m, d) = util::civil_from_days(((now + 19_800_000 - i * 86_400_000) / 86_400_000) as i64);
            (y, m, d)
        })
        .collect();
    let fmts: [DateFmt; 2] = [|d| format!("{}/{}/{}", pad2(d.2), pad2(d.1), d.0), |d| format!("{}-{}-{}", pad2(d.2), pad2(d.1), d.0)];
    let mut hist: Vec<Rec> = vec![];
    let mut fmt: Option<DateFmt> = None;
    'f: for f in fmts {
        for d in days.iter().take(3) {
            let r = dg_get(DG_HIST, &[("State", &st_name), ("Commodity", &com), ("Arrival_Date", &f(d))], 1000).await.unwrap_or_default();
            if !r.is_empty() {
                fmt = Some(f);
                hist.extend(r.iter().map(norm_rec));
                break 'f;
            }
        }
    }
    if let Some(f) = fmt {
        let done: HashSet<String> = hist.iter().map(|r| r.date.clone()).collect();
        let todo: Vec<String> = days.iter().filter(|d| !done.contains(&format!("{:04}-{:02}-{:02}", d.0, d.1, d.2))).map(f).collect();
        let (stn, comm) = (st_name.clone(), com.clone());
        let rows: Vec<Vec<Rec>> = futures_util::stream::StreamExt::collect(futures_util::stream::StreamExt::buffer_unordered(
            futures_util::stream::iter(todo.into_iter().map(|ds| {
                let (stn, comm) = (stn.clone(), comm.clone());
                async move {
                    dg_get(DG_HIST, &[("State", &stn), ("Commodity", &comm), ("Arrival_Date", &ds)], 1000)
                        .await
                        .map(|l| l.iter().map(norm_rec).collect())
                        .unwrap_or_default()
                }
            })),
            3,
        ))
        .await;
        for r in rows {
            hist.extend(r);
        }
    }
    let base = Base { at: util::now_ms(), commodity: Some(com), recs, hist };
    a.mandi.base.set(&key, base.clone());
    Ok(base)
}

fn median(list: &[&Rec]) -> f64 {
    let mut v: Vec<f64> = list.iter().map(|r| r.modal).filter(|x| *x > 0.0).collect();
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    if v.is_empty() {
        return 0.0;
    }
    let m = v.len() / 2;
    if v.len() % 2 == 1 {
        v[m]
    } else {
        js_round((v[m - 1] + v[m]) / 2.0)
    }
}

pub async fn handle(qm: &HashMap<String, String>) -> Response<Body> {
    let a = app();
    let crop: String = q(qm, "crop").to_lowercase().chars().filter(|c| c.is_ascii_lowercase()).collect();
    let state = {
        let s = q(qm, "state");
        js_slice(if s.is_empty() { "Maharashtra" } else { s }, 60)
    };
    let district = js_slice(q(qm, "district"), 60);
    let near = q(qm, "near") == "1";
    if q(qm, "crops") == "1" {
        return util::json(
            200,
            &json!({"crops": COMMODITY.iter().map(|(k, _)| *k).collect::<Vec<_>>(), "key": !a.cfg.dg_key.is_empty()}),
            Some("public, max-age=3600"),
        );
    }
    if a.cfg.dg_key.is_empty() {
        return util::json(503, &json!({"error": "unavailable", "code": "no_key"}), None);
    }
    let Some(names) = commodity(&crop) else { return util::json(400, &json!({"error": "no_crop", "code": "no_crop"}), None) };
    let mut states = vec![state.clone()];
    if near {
        if let Some((_, n)) = NEIGHBOURS.iter().find(|(k, _)| *k == state) {
            states.extend(n.iter().map(|s| s.to_string()));
        }
    }
    let got = futures_util::future::join_all(states.clone().into_iter().map(|st| {
        let crop = crop.clone();
        async move { state_base(&crop, &st).await }
    }))
    .await;
    if got.iter().any(|r| r.is_err()) {
        return util::json(502, &json!({"error": "unavailable", "code": "bad_key"}), None);
    }
    let bases: Vec<Base> = got.into_iter().map(|r| r.unwrap()).collect();

    let cut = util::ymd(util::now_ms() + 19_800_000 - 10 * 86_400_000);
    let mut order: Vec<String> = vec![];
    let mut by_m: HashMap<String, Vec<Rec>> = HashMap::new();
    for b in &bases {
        for r in b.recs.iter().chain(b.hist.iter()) {
            if r.market.is_empty() || !util::is_pos(r.modal) || r.date.is_empty() {
                continue;
            }
            let k = format!("{}|{}", nk(&r.market), nkv(Some(&r.district)));
            if !by_m.contains_key(&k) {
                order.push(k.clone());
            }
            by_m.entry(k).or_default().push(r.clone());
        }
    }
    let mut markets: Vec<Value> = vec![];
    for k in &order {
        let rs = &by_m[k];
        let mut day_order: Vec<String> = vec![];
        let mut days: HashMap<String, (Vec<String>, HashMap<String, Rec>)> = HashMap::new();
        for r in rs {
            /* same row from both datasets counted once */
            if !days.contains_key(&r.date) {
                day_order.push(r.date.clone());
            }
            let e = days.entry(r.date.clone()).or_insert_with(|| (vec![], HashMap::new()));
            let vk = format!("{}|{}", nkv(Some(&r.variety)), nkv(Some(&r.grade)));
            if !e.1.contains_key(&vk) {
                e.0.push(vk.clone());
            }
            e.1.insert(vk, r.clone());
        }
        let vals = |d: &str| -> Vec<&Rec> {
            let e = &days[d];
            e.0.iter().map(|k| &e.1[k]).collect()
        };
        let mut ds = day_order.clone();
        ds.sort();
        let Some(last) = ds.last().cloned() else { continue };
        if last < cut {
            continue;
        }
        let today = vals(&last);
        let prev_d = if ds.len() >= 2 { Some(ds[ds.len() - 2].clone()) } else { None };
        let prev_rows: Vec<&Rec> = prev_d.as_ref().map(|d| vals(d)).unwrap_or_default();
        let r0 = today[0];
        let mut varieties: Vec<&Rec> = today.clone();
        varieties.sort_by(|a, b| b.modal.partial_cmp(&a.modal).unwrap_or(std::cmp::Ordering::Equal));
        let mn = today.iter().map(|r| if r.min != 0.0 { r.min } else { r.modal }).fold(f64::INFINITY, f64::min);
        let mx = today.iter().map(|r| if r.max != 0.0 { r.max } else { r.modal }).fold(f64::NEG_INFINITY, f64::max);
        let trend: Vec<Value> = ds.iter().skip(ds.len().saturating_sub(8)).map(|d| json!({"d": d, "p": num(median(&vals(d)))})).collect();
        markets.push(json!({
            "market": r0.market, "district": r0.district, "state": r0.state, "date": last,
            "modal": num(median(&today)), "min": num(mn), "max": num(mx),
            "varieties": varieties.iter().map(|r| json!({"variety": r.variety, "grade": r.grade, "min": num(r.min), "max": num(r.max), "modal": num(r.modal)})).collect::<Vec<_>>(),
            "prev": if prev_rows.is_empty() { Value::Null } else { num(median(&prev_rows)) }, "prevDate": prev_d.map(Value::from).unwrap_or(Value::Null),
            "trend": trend
        }));
    }
    /* distance from the farmer (or from the chosen district) */
    let (lat, lon) = (parse_float(q(qm, "lat")), parse_float(q(qm, "lon")));
    let me: Option<(f64, f64)> = if lat.is_finite() && lon.is_finite() {
        Some((lat, lon))
    } else if !district.is_empty() {
        district_point(&district, &state).await
    } else {
        None
    };
    let jobs: Vec<(String, String, String)> =
        markets.iter().map(|m| (util::gs(m, "market"), util::js_string_opt(m.get("district")), util::js_string_opt(m.get("state")))).collect();
    let pts: Vec<Option<Value>> = futures_util::stream::StreamExt::collect(futures_util::stream::StreamExt::buffered(
        futures_util::stream::iter(jobs.into_iter().map(|(mk, di, st)| async move { market_point(&mk, &di, &st).await })),
        6,
    ))
    .await;
    for (m, p) in markets.iter_mut().zip(pts) {
        if let Some(p) = p {
            m["exact"] = p["exact"].clone();
            let t = util::gs(&p, "taluka");
            if !t.is_empty() {
                m["taluka"] = json!(t);
            }
            if let Some(me) = me {
                let pp = (p["lat"].as_f64().unwrap_or(f64::NAN), p["lon"].as_f64().unwrap_or(f64::NAN));
                let km = js_round(km_between(me, pp));
                m["km"] = if km.is_finite() { num(km) } else { Value::Null };
            }
        }
    }
    let kmv = |m: &Value| -> f64 { m.get("km").and_then(|k| k.as_f64()).unwrap_or(1e9) };
    markets
        .sort_by(|a, b| kmv(a).partial_cmp(&kmv(b)).unwrap_or(std::cmp::Ordering::Equal).then_with(|| util::gs(b, "date").cmp(&util::gs(a, "date"))));
    let latest = markets.iter().map(|m| util::gs(m, "date")).fold(String::new(), |a, d| if d > a { d } else { a });
    let at = bases.iter().map(|b| b.at).min().unwrap_or_else(util::now_ms);
    let comm = bases.first().and_then(|b| b.commodity.clone()).filter(|c| !c.is_empty()).unwrap_or_else(|| names[0].to_string());
    markets.truncate(120);
    util::json(
        200,
        &json!({"crop": crop, "commodity": comm, "state": state, "states": states, "near": near, "at": at, "latest": latest, "located": me.is_some(), "markets": markets}),
        Some(if a.cfg.on_vercel { "public, s-maxage=1800, stale-while-revalidate=3600" } else { "no-store" }),
    )
}
