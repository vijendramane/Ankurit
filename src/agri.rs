//! Fixed facts about pesticides and fertilisers (lib/agri-data.json): active ingredients with their IRAC / FRAC / HRAC
//! group, the banned and restricted lists for India, and Government-fixed fertiliser prices. They overrule the AI.

use crate::jsre::JsRe;
use crate::util::{js_slice, num};
use serde_json::{json, Map, Value};
use std::sync::LazyLock;

pub struct Active {
    pub n: String,
    re: JsRe,
    pub sys: String,
    pub group: String,
    pub gname: String,
}
struct Restricted {
    crops: Option<Vec<String>>,
    except: Vec<String>,
    when: Option<JsRe>,
    banned_unless: Option<JsRe>,
    banned_when: Option<JsRe>,
    farm_ban: bool,
    note: Map<String, Value>,
}
struct GovtPrice {
    id: String,
    re: JsRe,
    not: Option<JsRe>,
    price: Value,
    pack: Value,
    kg: Value,
    note: Map<String, Value>,
    source: Value,
    as_of: Value,
}
pub struct Agri {
    actives: Vec<Active>,
    banned: Vec<(String, String)>,
    restricted: Vec<(String, Restricted)>,
    govt: Vec<GovtPrice>,
    fert_re: JsRe,
}

pub static DATA_JSON: &str = include_str!("../lib/agri-data.json");
pub static AGRI: LazyLock<Agri> = LazyLock::new(|| Agri::from_json(DATA_JSON));

fn s(v: &Value) -> String {
    v.as_str().unwrap_or("").to_string()
}
fn opt_re(v: Option<&Value>) -> Option<JsRe> {
    v.and_then(|x| x.as_str()).filter(|x| !x.is_empty()).map(JsRe::i)
}
fn strs(v: Option<&Value>) -> Option<Vec<String>> {
    v.and_then(|x| x.as_array()).map(|l| l.iter().map(s).collect())
}

impl Agri {
    pub fn from_json(text: &str) -> Agri {
        let d: Value = serde_json::from_str(text).expect("lib/agri-data.json is not valid JSON");
        let actives = d["actives"]
            .as_array()
            .expect("actives")
            .iter()
            .map(|r| Active { n: s(&r[0]), re: JsRe::i(r[1].as_str().unwrap_or("")), sys: s(&r[2]), group: s(&r[3]), gname: s(&r[4]) })
            .collect();
        let banned = d["banned"].as_object().expect("banned").iter().map(|(k, v)| (k.clone(), s(v))).collect();
        let restricted = d["restricted"]
            .as_object()
            .expect("restricted")
            .iter()
            .map(|(k, v)| {
                (
                    k.clone(),
                    Restricted {
                        crops: strs(v.get("crops")),
                        except: strs(v.get("except")).unwrap_or_default(),
                        when: opt_re(v.get("when")),
                        banned_unless: opt_re(v.get("bannedUnless")),
                        banned_when: opt_re(v.get("bannedWhen")),
                        farm_ban: v.get("farmBan").and_then(|x| x.as_bool()).unwrap_or(false),
                        note: v["note"].as_object().cloned().unwrap_or_default(),
                    },
                )
            })
            .collect();
        let govt = d["govt_price"]
            .as_array()
            .expect("govt_price")
            .iter()
            .map(|g| GovtPrice {
                id: s(&g["id"]),
                re: JsRe::i(g["re"].as_str().unwrap_or("")),
                not: opt_re(g.get("not")),
                price: g["price"].clone(),
                pack: g["pack"].clone(),
                kg: g["kg"].clone(),
                note: g["note"].as_object().cloned().unwrap_or_default(),
                source: g["source"].clone(),
                as_of: g["asOf"].clone(),
            })
            .collect();
        Agri { actives, banned, restricted, govt, fert_re: JsRe::i(d["fert_re"].as_str().unwrap_or("")) }
    }
}

pub fn norm(s: &str) -> String {
    s.to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ")
}

#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub n: String,
    pub pct: Option<f64>,
    pub sys: String,
    pub group: String,
    pub gname: String,
}

static CYPER: LazyLock<JsRe> = LazyLock::new(|| JsRe::cs("cypermethrin"));
static NOT_CY_PERM: LazyLock<JsRe> = LazyLock::new(|| JsRe::cs("(^|[^y])permethrin"));
static PCT: LazyLock<JsRe> = LazyLock::new(|| {
    JsRe::cs(r"^[^+&,;]*?(\d{1,2}(?:\.\d{1,2})?)\s*(%|\s(?:w\/w|w\/v|sc|ec|wp|wg|wdg|sg|sl|od|zc|cs|gr|cg|ew|me|fs|ds|df|sp|se|ul)\b)")
});

/// Active ingredients named in a text, each with its strength (%) when written next to it, in the order they appear.
pub fn detect_actives(text: &str) -> Vec<Found> {
    let a = &*AGRI;
    let t = norm(text);
    let mut out: Vec<(Found, usize)> = Vec::new();
    for x in &a.actives {
        let Some((st, en)) = x.re.find(&t) else { continue };
        if out.iter().any(|(o, _)| o.n == x.n) {
            continue;
        }
        if x.n == "Permethrin" && CYPER.is_match(&t) && !NOT_CY_PERM.is_match(&t.replace("cypermethrin", "")) {
            continue;
        }
        let after = js_slice(&t[en..], 34);
        let pct = PCT.group(&after, 1).and_then(|p| p.parse::<f64>().ok());
        out.push((Found { n: x.n.clone(), pct, sys: x.sys.clone(), group: x.group.clone(), gname: x.gname.clone() }, st));
    }
    /* "Paraquat dichloride" also matches inside "paraquat dimethyl sulphate" text — keep only the more exact one */
    let has_dms = out.iter().any(|(o, _)| o.n == "Paraquat dimethyl sulphate");
    let mut out: Vec<(Found, usize)> = out.into_iter().filter(|(o, _)| !(o.n == "Paraquat dichloride" && has_dms)).collect();
    out.sort_by_key(|(_, at)| *at);
    out.into_iter().map(|(f, _)| f).collect()
}

/// Legal status of a product for India. crop = Ankurit crop id (optional).
pub fn legal_check(technical: &str, crop_id: &str, lang: &str) -> Value {
    let a = &*AGRI;
    let lang = if lang == "hi" || lang == "mr" { lang } else { "en" };
    let acts = detect_actives(technical);
    let t = norm(technical);
    let mut status = "ok".to_string();
    let mut items: Vec<Value> = Vec::new();
    for x in &acts {
        if let Some((_, order)) = a.banned.iter().find(|(k, _)| *k == x.n) {
            status = "banned".into();
            items.push(json!({"active": x.n, "level": "banned", "order": order}));
            continue;
        }
        let Some((_, r)) = a.restricted.iter().find(|(k, _)| *k == x.n) else { continue };
        if let Some(w) = &r.when {
            if !w.is_match(&t) {
                continue;
            }
        }
        let mut level = "restricted";
        if let Some(b) = &r.banned_unless {
            if !b.is_match(&t) {
                level = "banned";
            }
        }
        if let Some(b) = &r.banned_when {
            if b.is_match(&t) {
                level = "banned";
            }
        }
        if r.farm_ban {
            level = "banned";
        }
        let mut crop_banned = false;
        if !crop_id.is_empty() {
            if let Some(c) = &r.crops {
                crop_banned = (c.iter().any(|x| x == "*") && !r.except.iter().any(|x| x == crop_id)) || c.iter().any(|x| x == crop_id);
            }
        }
        if level == "banned" {
            status = "banned".into();
        } else if status != "banned" {
            status = if crop_banned {
                "crop_banned".into()
            } else if status == "crop_banned" {
                status
            } else {
                "restricted".into()
            };
        }
        items.push(json!({"active": x.n, "level": level, "cropBanned": crop_banned, "note": r.note.get(lang).cloned().unwrap_or(Value::Null)}));
    }
    json!({"status": status, "items": items})
}

/// Government-fixed retail price (urea, DAP) when the text names that fertiliser.
pub fn govt_price(text: &str, lang: &str) -> Option<Value> {
    let lang = if lang == "hi" || lang == "mr" { lang } else { "en" };
    let g = AGRI.govt.iter().find(|x| x.re.is_match(text) && !x.not.as_ref().map(|n| n.is_match(text)).unwrap_or(false))?;
    Some(
        json!({"id": g.id, "price": g.price, "pack": g.pack, "kg": g.kg, "note": g.note.get(lang).cloned().unwrap_or(Value::Null), "source": g.source, "asOf": g.as_of}),
    )
}

pub fn is_pest_active(a: &Found) -> bool {
    a.sys == "IRAC" || a.sys == "HRAC" || (a.sys == "FRAC" && a.n != "Sulphur")
}
pub fn looks_fertilizer(text: &str) -> bool {
    AGRI.fert_re.is_match(text) && !detect_actives(text).iter().any(is_pest_active)
}

pub fn pct_json(p: Option<f64>) -> Value {
    p.map(num).unwrap_or(Value::Null)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn data_loads() {
        assert!(AGRI.actives.len() > 200);
        assert!(AGRI.banned.len() > 40);
    }
    #[test]
    fn finds_actives_with_strength() {
        let a = detect_actives("Coragen chlorantraniliprole 18.5% SC");
        assert_eq!(a[0].n, "Chlorantraniliprole");
        assert_eq!(a[0].pct, Some(18.5));
        assert_eq!(a[0].group, "28");
        assert!(detect_actives("cypermethrin 10 ec").iter().all(|x| x.n != "Permethrin"));
        assert_eq!(legal_check("Endosulfan 35 EC", "", "en")["status"], "banned");
        assert_eq!(legal_check("Monocrotophos 36% SL", "", "en")["status"], "banned");
        assert_eq!(legal_check("dimethoate 30 ec", "tomato", "en")["status"], "crop_banned");
        assert_eq!(govt_price("Urea 45 kg", "en").unwrap()["price"], 266.5);
        assert!(govt_price("nano urea", "en").is_none());
        assert!(looks_fertilizer("19-19-19 water soluble"));
        assert!(!looks_fertilizer("emamectin 5 sg"));
    }
}
