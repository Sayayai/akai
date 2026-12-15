use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{OnceLock, RwLock};

const BUILTIN_ZH_CN: &str = include_str!("../../lang/zh_cn.toml");
const BUILTIN_EN_US: &str = include_str!("../../lang/en_us.toml");

/// Active UI language flag (`true` = Simplified Chinese `zh_cn`, `false` = English `en_us`).
/// Defaults to `true` matching `GeneralConfig::default().language = "zh_cn"`.
static USE_ZH: AtomicBool = AtomicBool::new(true);

struct I18nState {
    lang_code: String,
    lang_dir: Option<PathBuf>,
    zh_builtin: HashMap<String, String>,
    en_builtin: HashMap<String, String>,
    overrides: HashMap<String, String>,
}

static STATE: OnceLock<RwLock<I18nState>> = OnceLock::new();

fn state() -> &'static RwLock<I18nState> {
    STATE.get_or_init(|| {
        RwLock::new(I18nState {
            lang_code: "zh_cn".to_string(),
            lang_dir: None,
            zh_builtin: parse_lang_toml(BUILTIN_ZH_CN),
            en_builtin: parse_lang_toml(BUILTIN_EN_US),
            overrides: HashMap::new(),
        })
    })
}

fn parse_lang_toml(content: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let Ok(val) = toml::from_str::<toml::Value>(content) else {
        return map;
    };
    flatten_toml("", &val, &mut map);
    map
}

fn flatten_toml(prefix: &str, val: &toml::Value, out: &mut HashMap<String, String>) {
    match val {
        toml::Value::Table(table) => {
            for (k, v) in table {
                let next_key = if prefix.is_empty() {
                    k.clone()
                } else {
                    format!("{prefix}.{k}")
                };
                flatten_toml(&next_key, v, out);
            }
        }
        toml::Value::String(s) => {
            if !prefix.is_empty() {
                out.insert(prefix.to_string(), s.clone());
            }
        }
        _ => {}
    }
}

pub fn normalize_lang_code(lang: &str) -> String {
    if is_zh_code(lang) {
        "zh_cn".to_string()
    } else {
        let trimmed = lang.trim().to_ascii_lowercase().replace('-', "_");
        if trimmed.is_empty() || trimmed == "en" {
            "en_us".to_string()
        } else {
            trimmed
        }
    }
}

pub fn is_zh_code(lang: &str) -> bool {
    let trimmed = lang.trim();
    trimmed.is_empty()
        || trimmed.eq_ignore_ascii_case("zh")
        || trimmed.to_ascii_lowercase().starts_with("zh_")
        || trimmed.to_ascii_lowercase().starts_with("zh-")
}

pub fn set_language(lang: &str) {
    USE_ZH.store(is_zh_code(lang), Ordering::Relaxed);
    let norm = normalize_lang_code(lang);
    let mut guard = state().write().unwrap_or_else(|e| e.into_inner());
    guard.lang_code = norm.clone();
    let dir = guard.lang_dir.clone();
    guard.overrides = dir
        .as_deref()
        .map(|d| load_override_file(d, &norm))
        .unwrap_or_default();
}

/// Reloads language setting and optional external override file from `<config_dir>/akai/lang/<lang>.toml`.
pub fn reload_from_config(config_path: &Path, lang: &str) {
    USE_ZH.store(is_zh_code(lang), Ordering::Relaxed);
    let norm = normalize_lang_code(lang);
    let lang_dir = config_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("config"))
        .join("akai")
        .join("lang");

    let overrides = load_override_file(&lang_dir, &norm);
    let mut guard = state().write().unwrap_or_else(|e| e.into_inner());
    guard.lang_code = norm;
    guard.lang_dir = Some(lang_dir);
    guard.overrides = overrides;
}

fn load_override_file(lang_dir: &Path, norm_lang: &str) -> HashMap<String, String> {
    let path = lang_dir.join(format!("{norm_lang}.toml"));
    if !path.exists() {
        return HashMap::new();
    }
    match std::fs::read_to_string(&path) {
        Ok(content) => match toml::from_str::<toml::Value>(&content) {
            Ok(val) => {
                let mut map = HashMap::new();
                flatten_toml("", &val, &mut map);
                map
            }
            Err(err) => {
                log::warn!("Failed to parse language override {}: {err}", path.display());
                HashMap::new()
            }
        },
        Err(err) => {
            log::warn!("Failed to read language override {}: {err}", path.display());
            HashMap::new()
        }
    }
}

#[inline]
pub fn is_zh() -> bool {
    USE_ZH.load(Ordering::Relaxed)
}

/// Looks up a localized string by key for the active language.
/// Resolution order: `config/akai/lang/<lang>.toml` override -> built-in `<lang>.toml` -> built-in `en_us.toml` -> `key`.
pub fn get(key: &str) -> String {
    let guard = state().read().unwrap_or_else(|e| e.into_inner());
    if let Some(v) = guard.overrides.get(key) {
        return v.clone();
    }
    let primary = if is_zh_code(&guard.lang_code) {
        &guard.zh_builtin
    } else {
        &guard.en_builtin
    };
    if let Some(v) = primary.get(key) {
        return v.clone();
    }
    if let Some(v) = guard.en_builtin.get(key) {
        return v.clone();
    }
    key.to_string()
}

/// Looks up a localized string by key and replaces `{name}` placeholders.
pub fn fmt(key: &str, args: &[(&str, &str)]) -> String {
    let mut text = get(key);
    for (k, v) in args {
        let placeholder = format!("{{{k}}}");
        text = text.replace(&placeholder, v);
    }
    text
}

/// Looks up a localized string by key for an explicit language code.
pub fn get_for(lang: &str, key: &str) -> String {
    let guard = state().read().unwrap_or_else(|e| e.into_inner());
    if normalize_lang_code(lang) == guard.lang_code {
        if let Some(v) = guard.overrides.get(key) {
            return v.clone();
        }
    }
    let primary = if is_zh_code(lang) {
        &guard.zh_builtin
    } else {
        &guard.en_builtin
    };
    if let Some(v) = primary.get(key) {
        return v.clone();
    }
    if let Some(v) = guard.en_builtin.get(key) {
        return v.clone();
    }
    key.to_string()
}

/// Looks up a localized string by key for an explicit language code and replaces `{name}` placeholders.
pub fn fmt_for(lang: &str, key: &str, args: &[(&str, &str)]) -> String {
    let mut text = get_for(lang, key);
    for (k, v) in args {
        let placeholder = format!("{{{k}}}");
        text = text.replace(&placeholder, v);
    }
    text
}

#[inline]
pub fn tr(zh: &'static str, en: &'static str) -> &'static str {
    if is_zh() { zh } else { en }
}

#[inline]
pub fn tr_for(lang: &str, zh: &'static str, en: &'static str) -> &'static str {
    if is_zh_code(lang) { zh } else { en }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_code_detection_and_translation() {
        assert!(is_zh_code("zh_cn"));
        assert!(is_zh_code("ZH-CN"));
        assert!(is_zh_code("zh"));
        assert!(is_zh_code(""));
        assert!(!is_zh_code("en_us"));
        assert!(!is_zh_code("en"));

        assert_eq!(tr_for("zh_cn", "中文", "English"), "中文");
        assert_eq!(tr_for("en_us", "中文", "English"), "English");
        assert!(is_zh());
    }

    #[test]
    fn builtin_lookup_and_hot_reload_override() {
        assert_eq!(get_for("zh_cn", "common.no_permission"), "你没有权限执行此操作。");
        assert_eq!(get_for("en_us", "common.no_permission"), "No permission.");
        assert_eq!(get_for("en_us", "missing.key"), "missing.key");

        let tmp = std::env::temp_dir().join(format!("akai_i18n_test_{}", std::process::id()));
        let lang_dir = tmp.join("akai").join("lang");
        std::fs::create_dir_all(&lang_dir).unwrap();
        std::fs::write(
            lang_dir.join("zh_cn.toml"),
            "[common]\nno_permission = \"自定义无权限\"\n",
        )
        .unwrap();

        let cfg_path = tmp.join("akai.toml");
        reload_from_config(&cfg_path, "zh_cn");
        assert_eq!(get("common.no_permission"), "自定义无权限");

        // Restore default state
        std::fs::remove_dir_all(&tmp).ok();
        set_language("zh_cn");
    }
}
