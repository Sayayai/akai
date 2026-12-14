use std::sync::atomic::{AtomicBool, Ordering};

/// Active UI language flag (`true` = Simplified Chinese `zh_cn`, `false` = English `en_us`).
/// Defaults to `true` matching `GeneralConfig::default().language = "zh_cn"`.
static USE_ZH: AtomicBool = AtomicBool::new(true);

pub fn is_zh_code(lang: &str) -> bool {
    let trimmed = lang.trim();
    trimmed.is_empty()
        || trimmed.eq_ignore_ascii_case("zh")
        || trimmed.to_ascii_lowercase().starts_with("zh_")
        || trimmed.to_ascii_lowercase().starts_with("zh-")
}

pub fn set_language(lang: &str) {
    USE_ZH.store(is_zh_code(lang), Ordering::Relaxed);
}

#[inline]
pub fn is_zh() -> bool {
    USE_ZH.load(Ordering::Relaxed)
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
}
