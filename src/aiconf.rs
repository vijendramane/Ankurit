//! AI settings from lib/ai-config.json (the same file the Node server reads): answer settings per task, how Gemini models
//! are chosen, and the backup services. AI_CONFIG_FILE=/path/to/file.json uses another copy; environment variables still win.

use serde::Deserialize;
use std::collections::HashMap;
use std::sync::LazyLock;

pub static BUNDLED: &str = include_str!("../lib/ai-config.json");

#[derive(Clone, Debug, Deserialize)]
pub struct TaskConf {
    pub thinking_level: String,
    pub thinking_budget: u32,
    pub temperature: f64,
    pub top_p: f64,
    pub max_output_tokens: u32,
    pub first_byte_sec: u64,
}

#[derive(Clone, Debug, Deserialize, Default)]
pub struct BackupDefault {
    #[serde(default)]
    pub base: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub vision_model: String,
}

#[derive(Debug, Deserialize)]
struct GeminiRaw {
    aliases: Vec<String>,
    fallback_models: Vec<String>,
    family_pattern: String,
    skip_pattern: String,
    legacy_pattern: String,
    max_models: usize,
    lite_max_thinking: String,
    give_up_sec: u64,
}

#[derive(Debug, Deserialize)]
struct Raw {
    tasks: HashMap<String, TaskConf>,
    gemini: GeminiRaw,
    backups: HashMap<String, serde_json::Value>,
}

pub struct AiConf {
    pub tasks: HashMap<String, TaskConf>,
    pub aliases: Vec<String>,
    pub fallback_models: Vec<String>,
    pub family: regex::Regex,
    pub skip: regex::Regex,
    pub legacy: regex::Regex,
    pub max_models: usize,
    pub lite_max_thinking: String,
    pub give_up_sec: u64,
    pub backups: HashMap<String, BackupDefault>,
    pub backup_max_tokens: u32,
    pub no_sampling: regex::Regex,
    pub bad_model_minutes: u64,
}

impl AiConf {
    pub fn parse(text: &str) -> Result<AiConf, String> {
        let raw: Raw = serde_json::from_str(text).map_err(|e| e.to_string())?;
        for t in ["chat", "short", "guide", "json", "vision", "search"] {
            if !raw.tasks.contains_key(t) {
                return Err(format!("task \"{}\" is missing", t));
            }
        }
        let re = |p: &str| regex::Regex::new(p).map_err(|e| format!("pattern {:?}: {}", p, e));
        let mut backups = HashMap::new();
        let mut max_tokens = 8000;
        let mut no_sampling = String::from("gpt-oss");
        let mut bad_minutes = 60;
        for (k, v) in &raw.backups {
            match k.as_str() {
                "max_tokens" => max_tokens = v.as_u64().unwrap_or(8000) as u32,
                "no_sampling_pattern" => no_sampling = v.as_str().unwrap_or("gpt-oss").to_string(),
                "bad_model_minutes" => bad_minutes = v.as_u64().unwrap_or(60),
                _ if k.starts_with('_') => {}
                _ => {
                    let b: BackupDefault = serde_json::from_value(v.clone()).map_err(|e| format!("backup {}: {}", k, e))?;
                    backups.insert(k.clone(), b);
                }
            }
        }
        Ok(AiConf {
            tasks: raw.tasks,
            aliases: raw.gemini.aliases,
            fallback_models: raw.gemini.fallback_models,
            family: re(&raw.gemini.family_pattern)?,
            skip: re(&raw.gemini.skip_pattern)?,
            legacy: re(&raw.gemini.legacy_pattern)?,
            max_models: raw.gemini.max_models.max(1),
            lite_max_thinking: raw.gemini.lite_max_thinking,
            give_up_sec: raw.gemini.give_up_sec.max(10),
            backups,
            backup_max_tokens: max_tokens,
            no_sampling: re(&no_sampling)?,
            bad_model_minutes: bad_minutes,
        })
    }

    pub fn task(&self, name: &str) -> &TaskConf {
        self.tasks.get(name).unwrap_or_else(|| &self.tasks["chat"])
    }

    pub fn backup(&self, name: &str) -> BackupDefault {
        self.backups.get(name).cloned().unwrap_or_default()
    }
}

pub static AICONF: LazyLock<AiConf> = LazyLock::new(|| {
    if let Ok(path) = std::env::var("AI_CONFIG_FILE") {
        if !path.trim().is_empty() {
            match std::fs::read_to_string(path.trim()).map_err(|e| e.to_string()).and_then(|t| AiConf::parse(&t)) {
                Ok(c) => return c,
                Err(e) => eprintln!("[ankurit] AI_CONFIG_FILE could not be used ({}) — using lib/ai-config.json.", e),
            }
        }
    }
    AiConf::parse(BUNDLED).expect("lib/ai-config.json is not valid")
});

/// Thinking levels from least to most.
const LEVELS: [&str; 4] = ["minimal", "low", "medium", "high"];

/// The lower of two thinking levels (unknown names count as "medium").
pub fn cap_level<'a>(level: &'a str, cap: &'a str) -> &'a str {
    let rank = |l: &str| LEVELS.iter().position(|x| *x == l).unwrap_or(2);
    if rank(level) <= rank(cap) {
        level
    } else {
        cap
    }
}

/// Choose and order Gemini models from the names your key can use: aliases first (always the current model), then the
/// newest numbered Flash models, then Lite models. Names that are not Flash text models are left out.
pub fn order_models(names: &[String]) -> Vec<String> {
    let c = &*AICONF;
    let mut full_alias: Vec<String> = Vec::new();
    let mut lite_alias: Vec<String> = Vec::new();
    let mut full: Vec<(f64, String)> = Vec::new();
    let mut lite: Vec<(f64, String)> = Vec::new();
    for n in names {
        if c.skip.is_match(n) {
            continue;
        }
        let Some(cap) = c.family.captures(n) else { continue };
        let is_lite = cap.get(2).is_some();
        match cap.get(1).and_then(|v| v.as_str().parse::<f64>().ok()) {
            None if is_lite => lite_alias.push(n.clone()),
            None => full_alias.push(n.clone()),
            Some(v) if is_lite => lite.push((v, n.clone())),
            Some(v) => full.push((v, n.clone())),
        }
    }
    let by_config = |l: &mut Vec<String>| {
        l.sort_by_key(|n| c.aliases.iter().position(|a| a == n).unwrap_or(usize::MAX));
    };
    by_config(&mut full_alias);
    by_config(&mut lite_alias);
    let newest_first = |l: &mut Vec<(f64, String)>| l.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    newest_first(&mut full);
    newest_first(&mut lite);
    let full_list: Vec<String> = full_alias.into_iter().chain(full.into_iter().map(|x| x.1)).collect();
    let lite_list: Vec<String> = lite_alias.into_iter().chain(lite.into_iter().map(|x| x.1)).collect();
    let lite_slots = lite_list.len().min(2).min(c.max_models.saturating_sub(1));
    let full_slots = c.max_models.saturating_sub(lite_slots).max(1);
    let mut out: Vec<String> = full_list.into_iter().take(full_slots).collect();
    out.extend(lite_list.into_iter().take(lite_slots));
    if out.is_empty() {
        /* a key that lists only other Flash names: keep the old rule */
        out = names.iter().filter(|n| n.contains("flash") && !c.skip.is_match(n)).take(c.max_models).cloned().collect();
    }
    out
}

/// Gemini 1.x / 2.x: sampling settings and a thinking budget. Gemini 3 and newer: a thinking level, no sampling settings.
pub fn is_legacy(model: &str) -> bool {
    AICONF.legacy.is_match(model)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }
    #[test]
    fn bundled_config_is_valid() {
        let c = AiConf::parse(BUNDLED).unwrap();
        assert_eq!(c.task("vision").thinking_level, "high");
        assert!(c.backup("Groq").model.contains('/'));
    }
    #[test]
    fn models_are_ordered_newest_first_with_lite_last() {
        let names = s(&[
            "gemini-2.5-flash",
            "gemini-3.6-flash",
            "gemini-flash-latest",
            "gemini-3.8-flash",
            "gemini-2.5-flash-lite",
            "gemini-3.5-flash-lite",
            "gemini-flash-lite-latest",
            "gemini-3.1-flash-image",
            "gemini-3.8-flash-tts-preview",
            "gemini-2.5-pro",
            "gemini-3-flash-preview",
            "gemini-embedding-001",
            "gemini-4-argon",
        ]);
        assert_eq!(
            order_models(&names),
            s(&[
                "gemini-flash-latest",
                "gemini-3.8-flash",
                "gemini-3.6-flash",
                "gemini-2.5-flash",
                "gemini-flash-lite-latest",
                "gemini-3.5-flash-lite"
            ])
        );
        assert_eq!(order_models(&s(&["gemini-2.5-flash"])), s(&["gemini-2.5-flash"]));
        assert!(is_legacy("gemini-2.5-flash") && !is_legacy("gemini-flash-latest") && !is_legacy("gemini-3.8-flash"));
        assert_eq!(cap_level("high", "low"), "low");
        assert_eq!(cap_level("minimal", "low"), "minimal");
    }
}
