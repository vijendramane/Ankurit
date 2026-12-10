//! Settings from environment variables (and a local `.env` file), same names and rules as the old Node server.

use crate::aiconf::AICONF;
use std::collections::HashMap;
use std::env;
use std::path::{Path, PathBuf};

/// Reads `.env` once: `NAME=value`, `NAME="quoted value"`, `NAME=value  # comment`. Real environment variables win.
pub fn load_env_file(file: &Path) {
    let Ok(text) = std::fs::read_to_string(file) else { return };
    for line in text.lines() {
        let t = line.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}'); /* Notepad may start the file with a BOM */
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        let Some(eq) = t.find('=') else { continue };
        let name = t[..eq].trim();
        if name.is_empty() || !name.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_') {
            continue;
        }
        let mut v = t[eq + 1..].trim().to_string();
        if v.starts_with('"') || v.starts_with('\'') {
            let q = v.chars().next().unwrap();
            let rest = v[1..].to_string();
            if let Some(end) = rest.rfind(q) {
                v = rest[..end].to_string();
            }
        } else if let Some(i) = v.find(" #").or_else(|| v.find("\t#")) {
            v = v[..i].trim().to_string();
        }
        if env::var_os(name).is_none() {
            env::set_var(name, v);
        }
    }
}

pub fn var(name: &str) -> String {
    env::var(name).unwrap_or_default()
}
pub fn var_or(name: &str, default: &str) -> String {
    let v = var(name);
    if v.trim().is_empty() {
        default.to_string()
    } else {
        v
    }
}
fn truthy(name: &str) -> bool {
    matches!(var(name).trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes")
}
fn base(name: &str, default: &str) -> String {
    var_or(name, default).trim().trim_end_matches('/').to_string()
}

/// `key1,key2` / one per line / quoted — keys shorter than 11 characters are ignored.
pub fn split_keys(v: &str) -> Vec<String> {
    v.split(|c: char| c == ',' || c.is_whitespace())
        .map(|k| k.trim().trim_matches(|c| c == '"' || c == '\'').to_string())
        .filter(|k| k.len() > 10)
        .collect()
}

#[derive(Clone, Debug)]
pub struct Backup {
    /// shown in logs: "Groq", "Groq #2" (second key) …
    pub name: String,
    /// the service as named in lib/ai-config.json ("Groq", "Mistral", "OpenRouter", "Custom")
    pub service: String,
    pub key: String,
    pub base: String,
    pub model: String,
    pub vision: String,
}

/// Accepts "gemini-2.5-flash", "models/gemini-2.5-flash", " gemini-2.5-flash  # note".
pub fn clean_model(v: &str) -> String {
    let v = v.trim().trim_matches(|c| c == '"' || c == '\'');
    let v = if v.to_ascii_lowercase().starts_with("models/") { &v[7..] } else { v };
    let v = v.split_whitespace().next().unwrap_or("");
    let ok = !v.is_empty()
        && v.chars().next().map(|c| c.is_ascii_alphanumeric()).unwrap_or(false)
        && v.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-');
    if ok {
        v.to_string()
    } else {
        String::new()
    }
}

#[derive(Clone, Debug)]
pub struct Config {
    pub port: u16,
    pub on_vercel: bool,
    pub public_dir: PathBuf,
    pub root_dir: PathBuf,
    pub gemini_keys: Vec<String>,
    pub gemini_base: String,
    pub env_model: String,
    /// GEMINI_MODELS: your own model order (replaces the automatic choice)
    pub env_models: Vec<String>,
    pub backups: Vec<Backup>,
    pub web_search: bool,
    pub rate_per_min: usize,
    /// AI_TIMEOUT_SEC: the shortest wait for an answer to start, for every task (0 = only the per-task times in lib/ai-config.json)
    pub ai_timeout_ms: u64,
    /// per-phone / per-address requests per minute for each feature (LIMIT_<NAME>=phone/address)
    pub limits: HashMap<&'static str, (usize, usize)>,
    /// PRICE_SEARCH_SEC: time budget for one online price search
    pub price_search_ms: u64,
    pub fast_chat: bool,
    pub allowed_origins: Vec<String>,
    pub admin_token: String,
    pub news_ttl_ms: u64,
    pub news_feeds: String,
    pub weather_base: String,
    pub geocode_base: String,
    pub wiki_base: String,
    pub commons_base: String,
    pub nominatim_base: String,
    pub bdc_base: String,
    pub dg_key: String,
    pub dg_base: String,
}

impl Config {
    pub fn from_env(root: &Path) -> Config {
        let mut keys: Vec<String> = Vec::new();
        for n in ["GEMINI_API_KEY", "GEMINI_API_KEY_2", "GEMINI_API_KEY_3", "GEMINI_API_KEY_4", "GEMINI_API_KEY_5"] {
            for k in split_keys(&var(n)) {
                if !keys.contains(&k) {
                    keys.push(k);
                }
            }
        }
        let mut backups = Vec::new();
        let mut add = |name: &str, keys: String, base: String, model: String, vision: String| {
            if model.trim().is_empty() {
                return;
            }
            for (i, k) in split_keys(&keys).into_iter().enumerate() {
                backups.push(Backup {
                    name: if i == 0 { name.to_string() } else { format!("{} #{}", name, i + 1) },
                    service: name.to_string(),
                    key: k,
                    base: base.trim_end_matches('/').to_string(),
                    model: model.trim().to_string(),
                    vision: vision.trim().to_string(),
                });
            }
        };
        /* default base addresses and models come from lib/ai-config.json; the environment wins */
        for (name, prefix) in [("Groq", "GROQ"), ("Mistral", "MISTRAL"), ("OpenRouter", "OPENROUTER")] {
            let d = AICONF.backup(name);
            add(
                name,
                var(&format!("{}_API_KEY", prefix)),
                var_or(&format!("{}_BASE_URL", prefix), &d.base),
                var_or(&format!("{}_MODEL", prefix), &d.model),
                var_or(&format!("{}_VISION_MODEL", prefix), &d.vision_model),
            );
        }
        let d = AICONF.backup("Custom");
        let custom_model = var_or("OPENAI_MODEL", &d.model);
        let custom_vision = if truthy("OPENAI_VISION") { var_or("OPENAI_VISION_MODEL", &custom_model) } else { String::new() };
        add("Custom", var("OPENAI_API_KEY"), base("OPENAI_BASE_URL", &d.base), custom_model, custom_vision);
        let raw_model = var("GEMINI_MODEL");
        let env_model = clean_model(&raw_model);
        if !raw_model.trim().is_empty() && env_model.is_empty() {
            eprintln!(
                "[ankurit] GEMINI_MODEL in .env is not a valid model name (\"{}\") — ignoring it and choosing a model automatically.",
                raw_model
            );
        }
        let env_models: Vec<String> = var("GEMINI_MODELS").split(',').map(clean_model).filter(|m| !m.is_empty()).collect();
        let mut limits: HashMap<&'static str, (usize, usize)> = HashMap::new();
        for (name, phone, ip) in [
            ("mandi", 40, 1500),
            ("weather", 30, 1500),
            ("geo", 20, 400),
            ("article", 30, 1000),
            ("check", 12, 600),
            ("prices", 12, 600),
            ("schemes", 8, 200),
        ] {
            let v = var(&format!("LIMIT_{}", name.to_uppercase()));
            let mut it = v.split('/').map(|x| x.trim().parse::<usize>().ok());
            let (p, i) = (it.next().flatten().filter(|x| *x > 0).unwrap_or(phone), it.next().flatten().filter(|x| *x > 0).unwrap_or(ip));
            limits.insert(name, (p, i.max(p)));
        }
        Config {
            env_models,
            limits,
            price_search_ms: var_or("PRICE_SEARCH_SEC", "48").trim().parse::<u64>().unwrap_or(48).clamp(10, 110) * 1000,
            port: var_or("PORT", "3000").trim().parse().unwrap_or(3000),
            on_vercel: !var("VERCEL").is_empty(),
            public_dir: root.join("public"),
            root_dir: root.to_path_buf(),
            gemini_keys: keys,
            gemini_base: base("GEMINI_BASE_URL", "https://generativelanguage.googleapis.com"),
            env_model,
            backups,
            web_search: truthy("AI_WEB_SEARCH"),
            rate_per_min: var_or("RATE_LIMIT_PER_MIN", "30").trim().parse().unwrap_or(30),
            ai_timeout_ms: var("AI_TIMEOUT_SEC").trim().parse::<u64>().unwrap_or(0) * 1000,
            fast_chat: var("AI_FAST").trim().eq_ignore_ascii_case("groq"),
            allowed_origins: var("ALLOWED_ORIGINS")
                .split(',')
                .map(|x| x.trim().trim_end_matches('/').to_string())
                .filter(|x| !x.is_empty())
                .collect(),
            admin_token: var("ADMIN_TOKEN"),
            news_ttl_ms: var_or("NEWS_REFRESH_MIN", "15").trim().parse::<u64>().unwrap_or(15).max(5) * 60000,
            news_feeds: var("NEWS_FEEDS"),
            weather_base: base("WEATHER_BASE_URL", "https://api.open-meteo.com"),
            geocode_base: base("GEOCODE_BASE_URL", "https://geocoding-api.open-meteo.com"),
            wiki_base: base("WIKI_BASE_URL", "https://en.wikipedia.org"),
            commons_base: base("COMMONS_BASE_URL", "https://commons.wikimedia.org"),
            nominatim_base: base("NOMINATIM_BASE_URL", "https://nominatim.openstreetmap.org"),
            bdc_base: base("BDC_BASE_URL", "https://api.bigdatacloud.net"),
            dg_key: var("DATA_GOV_API_KEY").trim().to_string(),
            dg_base: base("DATA_GOV_BASE_URL", "https://api.data.gov.in"),
        }
    }
    pub fn any_ai(&self) -> bool {
        !self.gemini_keys.is_empty() || !self.backups.is_empty()
    }
    /// (per phone, per address) requests per minute for a feature.
    pub fn limit(&self, name: &str) -> (usize, usize) {
        self.limits.get(name).copied().unwrap_or((30, 600))
    }
}
