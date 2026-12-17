use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{OnceLock, RwLock};

use mod_api::CommandSource;

const BUILTIN_ZH_CN: &str = include_str!("../../lang/zh_cn.toml");
const BUILTIN_EN_US: &str = include_str!("../../lang/en_us.toml");

struct I18nState {
    default_lang: String,
    lang_dir: Option<PathBuf>,
    zh_builtin: HashMap<String, String>,
    en_builtin: HashMap<String, String>,
    /// Normalized language code -> flattened key/value overrides from `config/akai/lang/<lang>.toml`.
    overrides: HashMap<String, HashMap<String, String>>,
    /// Online player UUID -> normalized client language code from `ClientInformationUpdatedEvent`.
    player_langs: HashMap<u128, String>,
}

static STATE: OnceLock<RwLock<I18nState>> = OnceLock::new();

fn state() -> &'static RwLock<I18nState> {
    STATE.get_or_init(|| {
        RwLock::new(I18nState {
            default_lang: "zh_cn".to_string(),
            lang_dir: None,
            zh_builtin: parse_lang_toml(BUILTIN_ZH_CN),
            en_builtin: parse_lang_toml(BUILTIN_EN_US),
            overrides: HashMap::new(),
            player_langs: HashMap::new(),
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
    let trimmed = lang.trim().to_ascii_lowercase().replace('-', "_");
    if trimmed.is_empty() || trimmed == "zh" {
        "zh_cn".to_string()
    } else if trimmed == "en" {
        "en_us".to_string()
    } else {
        trimmed
    }
}

pub fn is_zh_code(lang: &str) -> bool {
    let b = lang.trim().as_bytes();
    b.is_empty()
        || (b.len() >= 2
            && b[0].eq_ignore_ascii_case(&b'z')
            && b[1].eq_ignore_ascii_case(&b'h')
            && (b.len() == 2 || b[2] == b'_' || b[2] == b'-'))
}

/// Records or updates a player's client language (e.g., `"zh_cn"`, `"en_us"`, `"zh_tw"`).
pub fn set_player_language(uuid: u128, lang: &str) {
    let norm = normalize_lang_code(lang);
    let mut guard = state().write().unwrap_or_else(|e| e.into_inner());
    guard.player_langs.insert(uuid, norm);
}

/// Clears cached client language when a player disconnects.
pub fn remove_player_language(uuid: u128) {
    let mut guard = state().write().unwrap_or_else(|e| e.into_inner());
    guard.player_langs.remove(&uuid);
}

/// Returns the player's known client language, falling back to `"zh_cn"` if unreported.
pub fn player_language(uuid: u128) -> String {
    let guard = state().read().unwrap_or_else(|e| e.into_inner());
    guard
        .player_langs
        .get(&uuid)
        .cloned()
        .unwrap_or_else(|| guard.default_lang.clone())
}

pub fn is_player_zh(uuid: u128) -> bool {
    let lang = player_language(uuid);
    is_zh_code(&lang)
}

/// Reloads all external override files from `<config_dir>/akai/lang/*.toml`.
pub fn reload_overrides(config_path: &Path) {
    let lang_dir = config_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("config"))
        .join("akai")
        .join("lang");

    let overrides = load_all_overrides(&lang_dir);
    let mut guard = state().write().unwrap_or_else(|e| e.into_inner());
    guard.lang_dir = Some(lang_dir);
    guard.overrides = overrides;
}

fn load_all_overrides(lang_dir: &Path) -> HashMap<String, HashMap<String, String>> {
    let mut result = HashMap::new();
    let Ok(entries) = std::fs::read_dir(lang_dir) else {
        return result;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("toml") {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let norm = normalize_lang_code(stem);
        match std::fs::read_to_string(&path) {
            Ok(content) => match toml::from_str::<toml::Value>(&content) {
                Ok(val) => {
                    let mut map = HashMap::new();
                    flatten_toml("", &val, &mut map);
                    result.insert(norm, map);
                }
                Err(err) => {
                    log::warn!("Failed to parse language override {}: {err}", path.display());
                }
            },
            Err(err) => {
                log::warn!("Failed to read language override {}: {err}", path.display());
            }
        }
    }
    result
}

/// Looks up a localized string for the default/console language (`zh_cn`).
pub fn get(key: &str) -> String {
    let guard = state().read().unwrap_or_else(|e| e.into_inner());
    lookup_locked(&guard, &guard.default_lang, key)
}

/// Looks up a localized string for the default/console language and replaces `{name}` placeholders.
pub fn fmt(key: &str, args: &[(&str, &str)]) -> String {
    replace_args(get(key), args)
}

/// Looks up a localized string for a specific player based on their client language.
pub fn get_for_player(uuid: u128, key: &str) -> String {
    let guard = state().read().unwrap_or_else(|e| e.into_inner());
    let lang = guard
        .player_langs
        .get(&uuid)
        .map(String::as_str)
        .unwrap_or(&guard.default_lang);
    lookup_locked(&guard, lang, key)
}

/// Looks up a localized string for a specific player and replaces `{name}` placeholders.
pub fn fmt_for_player(uuid: u128, key: &str, args: &[(&str, &str)]) -> String {
    replace_args(get_for_player(uuid, key), args)
}

/// Looks up a localized string for a command source (player's client language or console default).
pub fn get_for_source(source: &CommandSource, key: &str) -> String {
    match source {
        CommandSource::Player { player, .. } => get_for_player(player.uuid(), key),
        _ => get(key),
    }
}

/// Looks up a localized string for a command source and replaces `{name}` placeholders.
pub fn fmt_for_source(source: &CommandSource, key: &str, args: &[(&str, &str)]) -> String {
    replace_args(get_for_source(source, key), args)
}

/// Looks up a localized string by key for an explicit language code.
/// Resolution order:
/// 1. `config/akai/lang/<norm_lang>.toml` override
/// 2. `config/akai/lang/zh_cn.toml` override (if Chinese variant like `zh_tw`)
/// 3. Built-in `zh_cn.toml` (if Chinese) or `en_us.toml` (otherwise)
/// 4. Built-in `en_us.toml` fallback
/// 5. Raw `key`
pub fn get_for(lang: &str, key: &str) -> String {
    let guard = state().read().unwrap_or_else(|e| e.into_inner());
    lookup_locked(&guard, lang, key)
}

/// Looks up a localized string by key for an explicit language code and replaces `{name}` placeholders.
pub fn fmt_for(lang: &str, key: &str, args: &[(&str, &str)]) -> String {
    replace_args(get_for(lang, key), args)
}

fn lookup_locked(guard: &I18nState, lang: &str, key: &str) -> String {
    let norm: std::borrow::Cow<'_, str> =
        if lang.bytes().all(|b| b.is_ascii_lowercase() || b == b'_' || b.is_ascii_digit()) {
            std::borrow::Cow::Borrowed(lang)
        } else {
            std::borrow::Cow::Owned(normalize_lang_code(lang))
        };
    let is_zh = is_zh_code(&norm);
    if let Some(table) = guard.overrides.get(norm.as_ref())
        && let Some(v) = table.get(key)
    {
        return v.clone();
    }
    if is_zh
        && norm != "zh_cn"
        && let Some(table) = guard.overrides.get("zh_cn")
        && let Some(v) = table.get(key)
    {
        return v.clone();
    }
    if !is_zh
        && norm != "en_us"
        && let Some(table) = guard.overrides.get("en_us")
        && let Some(v) = table.get(key)
    {
        return v.clone();
    }
    let primary = if is_zh {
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

fn replace_args(text: String, args: &[(&str, &str)]) -> String {
    if args.is_empty() || !text.contains('{') {
        return text;
    }
    let mut out = String::with_capacity(text.len() + 32);
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'{'
            && let Some(rel_end) = text[i + 1..].find('}')
        {
            let key = &text[i + 1..i + 1 + rel_end];
            if let Some((_, val)) = args.iter().find(|(k, _)| *k == key) {
                out.push_str(val);
                i += rel_end + 2;
                continue;
            }
        }
        let Some(ch) = text[i..].chars().next() else {
            break;
        };
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

#[inline]
pub fn tr_for(lang: &str, zh: &'static str, en: &'static str) -> &'static str {
    if is_zh_code(lang) { zh } else { en }
}

#[cfg(test)]
mod tests {
    use super::*;

    static I18N_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn language_code_detection_and_per_player_resolution() {
        let _guard = I18N_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        assert!(is_zh_code("zh_cn"));
        assert!(is_zh_code("ZH-CN"));
        assert!(is_zh_code("zh_tw"));
        assert!(is_zh_code("zh"));
        assert!(is_zh_code(""));
        assert!(!is_zh_code("en_us"));
        assert!(!is_zh_code("en_gb"));
        assert!(!is_zh_code("ja_jp"));

        assert_eq!(tr_for("zh_cn", "中文", "English"), "中文");
        assert_eq!(tr_for("en_us", "中文", "English"), "English");

        let alice = 0x1001u128;
        let bob = 0x1002u128;
        set_player_language(alice, "zh_cn");
        set_player_language(bob, "en_us");

        assert!(is_player_zh(alice));
        assert!(!is_player_zh(bob));
        assert_eq!(
            get_for_player(alice, "common.no_permission"),
            "你没有权限执行此操作。"
        );
        assert_eq!(get_for_player(bob, "common.no_permission"), "No permission.");

        // Live language switch
        set_player_language(bob, "zh_tw");
        assert!(is_player_zh(bob));
        assert_eq!(
            get_for_player(bob, "common.no_permission"),
            "你没有权限执行此操作。"
        );

        remove_player_language(alice);
        remove_player_language(bob);
    }

    #[test]
    fn builtin_lookup_and_hot_reload_override() {
        let _guard = I18N_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        assert_eq!(
            get_for("zh_cn", "common.no_permission"),
            "你没有权限执行此操作。"
        );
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
        std::fs::write(
            lang_dir.join("en_us.toml"),
            "[common]\nno_permission = \"Custom denied\"\n",
        )
        .unwrap();

        let cfg_path = tmp.join("akai.toml");
        reload_overrides(&cfg_path);
        assert_eq!(get_for("zh_cn", "common.no_permission"), "自定义无权限");
        assert_eq!(get_for("en_us", "common.no_permission"), "Custom denied");

        // Restore clean state
        std::fs::remove_dir_all(&tmp).ok();
        reload_overrides(&cfg_path);
    }

    #[test]
    fn replace_args_is_single_pass_and_blocks_placeholder_injection() {
        let out = replace_args("{a} -> {b}".to_string(), &[("a", "{b}"), ("b", "SECRET")]);
        assert_eq!(out, "{b} -> SECRET");
    }
}
