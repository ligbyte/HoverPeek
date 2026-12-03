#[allow(non_snake_case)]
mod catalog;

use std::sync::RwLock;

use windows::Win32::Globalization::{GetUserDefaultLocaleName, GetACP};

static LANG: RwLock<String> = RwLock::new(String::new());

pub fn init(language: &str) {
    set_language(language);
}

pub fn set_language(language: &str) {
    let lang = if is_supported(language) {
        canonical(language)
    } else {
        detect_system_language()
    };
    *LANG.write().expect("language lock") = lang;
}

pub fn language() -> String {
    let guard = LANG.read().expect("language lock");
    if guard.is_empty() {
        drop(guard);
        detect_system_language()
    } else {
        guard.clone()
    }
}

pub fn t(key: &str) -> String {
    let lang = language();
    catalog::lookup(&lang, key)
        .or_else(|| catalog::lookup("en", key))
        .or_else(|| catalog::lookup("zh-TW", key))
        .unwrap_or(key)
        .to_string()
}

pub fn tf(key: &str, args: &[&str]) -> String {
    let mut text = t(key);
    for (index, arg) in args.iter().enumerate() {
        text = text.replace(&format!("{{{index}}}"), arg);
    }
    text
}

pub fn is_supported(code: &str) -> bool {
    matches!(
        code.to_ascii_lowercase().as_str(),
        "zh-tw" | "zh-cn" | "en" | "ja" | "ko" | "ru"
    )
}

fn canonical(code: &str) -> String {
    match code.to_ascii_lowercase().as_str() {
        "zh-tw" => "zh-TW".to_string(),
        "zh-cn" => "zh-CN".to_string(),
        "en" => "en".to_string(),
        "ja" => "ja".to_string(),
        "ko" => "ko".to_string(),
        "ru" => "ru".to_string(),
        _ => detect_system_language(),
    }
}

pub fn languages() -> &'static [(&'static str, &'static str)] {
    &[
        ("zh-TW", "繁體中文"),
        ("zh-CN", "简体中文"),
        ("en", "English"),
        ("ja", "日本語"),
        ("ko", "한국어"),
        ("ru", "Русский"),
    ]
}

/// Match Windows display language the same way HoverPeek does:
/// zh-TW / zh-HK / zh-MO / zh-Hant → Traditional; other Chinese → Simplified.
pub fn detect_system_language() -> String {
    let mut buf = [0u16; 85];
    let n = unsafe { GetUserDefaultLocaleName(&mut buf) };
    let name = if n > 1 {
        String::from_utf16_lossy(&buf[..(n as usize) - 1])
    } else {
        String::new()
    };
    detect_from_locale_name(&name)
}

pub fn detect_from_locale_name(name: &str) -> String {
    let mut current = name;
    loop {
        match current {
            "zh-TW" | "zh-HK" | "zh-MO" | "zh-Hant" => return "zh-TW".to_string(),
            "zh-CN" | "zh-SG" | "zh-Hans" => return "zh-CN".to_string(),
            _ => {}
        }
        if let Some((head, _)) = current.split_once('-') {
            if head == "zh" {
                return "zh-CN".to_string();
            }
            if matches!(head, "en" | "ja" | "ko" | "ru") {
                return head.to_string();
            }
            current = head;
            continue;
        }
        return match current {
            "zh" => "zh-CN".to_string(),
            "en" | "ja" | "ko" | "ru" => current.to_string(),
            _ => "en".to_string(),
        };
    }
}

pub fn system_ansi_encoding() -> &'static encoding_rs::Encoding {
    match unsafe { GetACP() } {
        950 => encoding_rs::BIG5,
        936 => encoding_rs::GBK,
        932 => encoding_rs::SHIFT_JIS,
        949 => encoding_rs::EUC_KR,
        1250 => encoding_rs::WINDOWS_1250,
        1251 => encoding_rs::WINDOWS_1251,
        1252 => encoding_rs::WINDOWS_1252,
        1253 => encoding_rs::WINDOWS_1253,
        1254 => encoding_rs::WINDOWS_1254,
        1255 => encoding_rs::WINDOWS_1255,
        1256 => encoding_rs::WINDOWS_1256,
        1257 => encoding_rs::WINDOWS_1257,
        1258 => encoding_rs::WINDOWS_1258,
        65001 => encoding_rs::UTF_8,
        _ => encoding_rs::WINDOWS_1252,
    }
}

#[cfg(test)]
mod tests {
    use super::detect_from_locale_name;

    #[test]
    fn chinese_variants() {
        assert_eq!(detect_from_locale_name("zh-TW"), "zh-TW");
        assert_eq!(detect_from_locale_name("zh-HK"), "zh-TW");
        assert_eq!(detect_from_locale_name("zh-MO"), "zh-TW");
        assert_eq!(detect_from_locale_name("zh-Hant"), "zh-TW");
        assert_eq!(detect_from_locale_name("zh-CN"), "zh-CN");
        assert_eq!(detect_from_locale_name("zh-SG"), "zh-CN");
        assert_eq!(detect_from_locale_name("zh-Hans"), "zh-CN");
        assert_eq!(detect_from_locale_name("zh"), "zh-CN");
    }

    #[test]
    fn other_languages_fall_back() {
        assert_eq!(detect_from_locale_name("ja-JP"), "ja");
        assert_eq!(detect_from_locale_name("ru-RU"), "ru");
        assert_eq!(detect_from_locale_name("fr-FR"), "en");
        assert_eq!(detect_from_locale_name(""), "en");
    }
}
