//! The Rust helpers must give exactly the answers of the Node helpers they replace (tests/golden.json, made by tools/make-golden.js).

use ankurit::{agri, prices};
use serde_json::{json, Value};

fn golden() -> Value {
    serde_json::from_str(include_str!("golden.json")).expect("golden.json")
}

/// JSON equality where numbers are compared by value (459 == 459.0).
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => (x.as_f64().unwrap() - y.as_f64().unwrap()).abs() < 1e-9,
        (Value::Array(x), Value::Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(p, q)| same(p, q)),
        (Value::Object(x), Value::Object(y)) => x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).map(|w| same(v, w)).unwrap_or(false)),
        _ => a == b,
    }
}
fn nan_null(f: f64) -> Value {
    if f.is_nan() {
        Value::Null
    } else {
        json!(f)
    }
}
fn want_of(w: &Value) -> prices::Want {
    prices::build_want(w[0].as_str().unwrap(), w[1].as_str().unwrap(), w[2].as_str().unwrap())
}

#[test]
fn agri_facts_match_node() {
    let g = golden();
    let mut bad = Vec::new();
    for c in g["agri"].as_array().unwrap() {
        let (t, crop, lang) = (c["text"].as_str().unwrap(), c["crop"].as_str().unwrap(), c["lang"].as_str().unwrap());
        let det: Vec<Value> =
            agri::detect_actives(t).iter().map(|a| json!({"n": a.n, "pct": a.pct, "sys": a.sys, "group": a.group, "gname": a.gname})).collect();
        if !same(&Value::Array(det.clone()), &c["detect"]) {
            bad.push(format!("detect {:?}: {} vs {}", t, json!(det), c["detect"]));
        }
        let legal = agri::legal_check(t, crop, lang);
        if !same(&legal, &c["legal"]) {
            bad.push(format!("legal {:?} {}: {} vs {}", t, crop, legal, c["legal"]));
        }
        let govt = agri::govt_price(t, lang).unwrap_or(Value::Null);
        if !same(&govt, &c["govt"]) {
            bad.push(format!("govt {:?}: {} vs {}", t, govt, c["govt"]));
        }
        if json!(agri::looks_fertilizer(t)) != c["fert"] {
            bad.push(format!("fert {:?}", t));
        }
    }
    assert!(bad.is_empty(), "{} differences:\n{}", bad.len(), bad.join("\n"));
}

#[test]
fn price_helpers_match_node() {
    let g = golden();
    let mut bad = Vec::new();
    for c in g["packs"].as_array().unwrap() {
        let got =
            prices::parse_pack(c["in"].as_str().unwrap()).map(|p| json!({"qty": p.qty, "unit": p.unit, "label": p.label})).unwrap_or(Value::Null);
        if !same(&got, &c["out"]) {
            bad.push(format!("pack {:?}: {} vs {}", c["in"], got, c["out"]));
        }
    }
    for c in g["tokens"].as_array().unwrap() {
        let got = json!(prices::brand_tokens(c["in"].as_str().unwrap()));
        if got != c["out"] {
            bad.push(format!("tokens {:?}: {} vs {}", c["in"], got, c["out"]));
        }
    }
    for c in g["want"].as_array().unwrap() {
        let w = prices::build_want(c["q"].as_str().unwrap(), c["tech"].as_str().unwrap(), c["kind"].as_str().unwrap());
        let got = json!({"tokens": w.tokens, "actives": w.actives.iter().map(|(n, p)| json!({"n": n, "pct": p})).collect::<Vec<_>>(), "fert": w.fert, "grade": w.grade});
        if !same(&got, &c["out"]) {
            bad.push(format!("want {:?}: {} vs {}", c["q"], got, c["out"]));
        }
    }
    for c in g["match"].as_array().unwrap() {
        let got = match prices::match_kind(c["name"].as_str().unwrap(), c["desc"].as_str().unwrap(), &want_of(&c["want"])) {
            Some(prices::Kind::Exact) => json!("exact"),
            Some(prices::Kind::Same) => json!("same"),
            None => Value::Null,
        };
        if got != c["out"] {
            bad.push(format!("match {:?}: {} vs {}", c["name"], got, c["out"]));
        }
    }
    for c in g["extract"].as_array().unwrap() {
        let ai = if c["ai"].is_null() {
            None
        } else {
            Some(prices::AiOffer {
                store: String::new(),
                url: String::new(),
                title: c["ai"]["title"].as_str().unwrap_or("").into(),
                pack: String::new(),
                price: prices::num(c["ai"].get("price")),
                mrp: prices::num(c["ai"].get("mrp")),
                in_stock: None,
            })
        };
        let p = prices::extract(c["html"].as_str().unwrap(), &want_of(&c["want"]), ai.as_ref());
        let got = json!({"name": p.name, "desc": p.desc, "method": p.method, "offers": p.offers.iter().map(|o| json!({"name": o.name, "price": o.price, "mrp": nan_null(o.mrp), "avail": o.avail})).collect::<Vec<_>>()});
        if !same(&got, &c["out"]) {
            bad.push(format!("extract {}:\n   rust {}\n   node {}", c["html"].as_str().unwrap().chars().take(80).collect::<String>(), got, c["out"]));
        }
    }
    for c in g["seen"].as_array().unwrap() {
        if json!(prices::seen_as_price(c["html"].as_str().unwrap(), c["price"].as_f64().unwrap())) != c["out"] {
            bad.push(format!("seen {:?} {}", c["html"], c["price"]));
        }
    }
    for c in g["private"].as_array().unwrap() {
        let ip: std::net::IpAddr = c["ip"].as_str().unwrap().parse().unwrap();
        if json!(prices::private_ip(ip)) != c["out"] {
            bad.push(format!("private {}", c["ip"]));
        }
    }
    for c in g["urls"].as_array().unwrap() {
        let ok = url::Url::parse(c["url"].as_str().unwrap()).map(|u| prices::url_allowed(&u)).unwrap_or(false);
        if json!(ok) != c["out"] {
            bad.push(format!("url {}", c["url"]));
        }
    }
    for c in g["aioffers"].as_array().unwrap() {
        let got: Vec<Value> = prices::ai_offers_from(c["text"].as_str().unwrap())
            .iter()
            .map(|o| json!({"store": o.store, "url": o.url, "title": o.title, "pack": o.pack, "price": nan_null(o.price), "mrp": nan_null(o.mrp)}))
            .collect();
        if !same(&json!(got), &c["out"]) {
            bad.push(format!("aioffers {:?}: {} vs {}", c["text"], json!(got), c["out"]));
        }
    }
    assert!(bad.is_empty(), "{} differences:\n{}", bad.len(), bad.join("\n"));
}
