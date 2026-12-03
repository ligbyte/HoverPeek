use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::i18n;
use crate::logutil;

pub const CURRENT_VERSION: i32 = 2;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct AppSettings {
    #[serde(deserialize_with = "de_i32")]
    pub settings_version: i32,
    #[serde(deserialize_with = "de_i32")]
    pub hover_delay_ms: i32,
    #[serde(deserialize_with = "de_i32")]
    pub jitter_tolerance_px: i32,
    #[serde(deserialize_with = "de_i32")]
    pub auto_close_delay_ms: i32,
    #[serde(deserialize_with = "de_f64")]
    pub window_width: f64,
    #[serde(deserialize_with = "de_f64")]
    pub window_height: f64,
    pub center_window: bool,
    #[serde(deserialize_with = "de_i32")]
    pub fade_in_duration_ms: i32,
    #[serde(deserialize_with = "de_i32")]
    pub fade_out_duration_ms: i32,
    #[serde(deserialize_with = "de_i32")]
    pub image_max_dimension: i32,
    pub enable_gif_animation: bool,
    pub show_quick_thumbnail: bool,
    #[serde(deserialize_with = "de_i64")]
    pub text_max_file_size_mb: i64,
    #[serde(deserialize_with = "de_i32")]
    pub text_max_lines: i32,
    #[serde(deserialize_with = "de_i32")]
    pub text_font_size: i32,
    pub text_font_family: String,
    pub enable_markdown_rendering: bool,
    pub enable_syntax_highlighting: bool,
    pub video_auto_play: bool,
    pub video_muted: bool,
    pub archive_auto_expand: bool,
    pub start_with_windows: bool,
    pub language: String,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            settings_version: CURRENT_VERSION,
            hover_delay_ms: 400,
            jitter_tolerance_px: 8,
            auto_close_delay_ms: 400,
            window_width: 800.0,
            window_height: 600.0,
            center_window: false,
            fade_in_duration_ms: 60,
            fade_out_duration_ms: 60,
            image_max_dimension: 800,
            enable_gif_animation: true,
            show_quick_thumbnail: true,
            text_max_file_size_mb: 1,
            text_max_lines: 1000,
            text_font_size: 12,
            text_font_family: "Cascadia Mono, Consolas".to_string(),
            enable_markdown_rendering: true,
            enable_syntax_highlighting: true,
            video_auto_play: true,
            video_muted: true,
            archive_auto_expand: true,
            start_with_windows: false,
            language: i18n::detect_system_language(),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Range {
    pub min: f64,
    pub max: f64,
}

impl Range {
    pub const fn new(min: f64, max: f64) -> Self {
        Self { min, max }
    }

    pub fn contains(self, v: f64) -> bool {
        v >= self.min && v <= self.max
    }

    pub fn clamp(self, v: f64) -> f64 {
        v.clamp(self.min, self.max)
    }
}

pub struct Limits;

impl Limits {
    pub const HOVER_DELAY_MS: Range = Range::new(100.0, 3000.0);
    pub const JITTER_TOLERANCE_PX: Range = Range::new(1.0, 50.0);
    pub const AUTO_CLOSE_DELAY_MS: Range = Range::new(0.0, 3000.0);
    pub const WINDOW_WIDTH: Range = Range::new(320.0, 3840.0);
    pub const WINDOW_HEIGHT: Range = Range::new(240.0, 2160.0);
    pub const FADE_DURATION_MS: Range = Range::new(0.0, 1000.0);
    pub const IMAGE_MAX_DIMENSION: Range = Range::new(200.0, 4096.0);
    pub const TEXT_MAX_FILE_SIZE_MB: Range = Range::new(1.0, 50.0);
    pub const TEXT_MAX_LINES: Range = Range::new(50.0, 100_000.0);
    pub const TEXT_FONT_SIZE: Range = Range::new(8.0, 32.0);

    pub fn normalize(settings: &AppSettings) -> AppSettings {
        let mut n = settings.clone();
        n.hover_delay_ms = Self::HOVER_DELAY_MS.clamp(settings.hover_delay_ms as f64) as i32;
        n.jitter_tolerance_px = Self::JITTER_TOLERANCE_PX.clamp(settings.jitter_tolerance_px as f64) as i32;
        n.auto_close_delay_ms = Self::AUTO_CLOSE_DELAY_MS.clamp(settings.auto_close_delay_ms as f64) as i32;
        n.window_width = Self::WINDOW_WIDTH.clamp(settings.window_width);
        n.window_height = Self::WINDOW_HEIGHT.clamp(settings.window_height);
        n.fade_in_duration_ms = Self::FADE_DURATION_MS.clamp(settings.fade_in_duration_ms as f64) as i32;
        n.fade_out_duration_ms = Self::FADE_DURATION_MS.clamp(settings.fade_out_duration_ms as f64) as i32;
        n.image_max_dimension = Self::IMAGE_MAX_DIMENSION.clamp(settings.image_max_dimension as f64) as i32;
        n.text_max_file_size_mb = Self::TEXT_MAX_FILE_SIZE_MB.clamp(settings.text_max_file_size_mb as f64) as i64;
        n.text_max_lines = Self::TEXT_MAX_LINES.clamp(settings.text_max_lines as f64) as i32;
        n.text_font_size = Self::TEXT_FONT_SIZE.clamp(settings.text_font_size as f64) as i32;
        if settings.text_font_family.trim().is_empty() {
            n.text_font_family = AppSettings::default().text_font_family;
        }
        if !i18n::is_supported(&settings.language) {
            n.language = AppSettings::default().language;
        }
        n
    }

    /// v1 stored CenterWindow = true as an unused default and used slower fade / hover timings.
    pub fn migrate(settings: AppSettings) -> AppSettings {
        if settings.settings_version >= CURRENT_VERSION {
            return settings;
        }
        let defaults = AppSettings::default();
        let mut migrated = settings;
        migrated.center_window = defaults.center_window;
        if migrated.fade_in_duration_ms == 150 {
            migrated.fade_in_duration_ms = defaults.fade_in_duration_ms;
        }
        if migrated.fade_out_duration_ms == 100 {
            migrated.fade_out_duration_ms = defaults.fade_out_duration_ms;
        }
        if migrated.hover_delay_ms == 500 {
            migrated.hover_delay_ms = defaults.hover_delay_ms;
        }
        if migrated.auto_close_delay_ms == 600 {
            migrated.auto_close_delay_ms = defaults.auto_close_delay_ms;
        }
        migrated.show_quick_thumbnail = true;
        migrated.settings_version = CURRENT_VERSION;
        migrated
    }
}

pub struct SettingsService {
    path: PathBuf,
    current: AppSettings,
}

impl SettingsService {
    pub fn open() -> Self {
        Self::with_path(default_settings_path())
    }

    pub fn with_path(path: PathBuf) -> Self {
        let current = load_settings(&path);
        Self { path, current }
    }

    pub fn current(&self) -> AppSettings {
        self.current.clone()
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn save(&mut self, settings: &AppSettings) -> Result<AppSettings, String> {
        let mut normalized = Limits::normalize(settings);
        normalized.settings_version = CURRENT_VERSION;
        write_file(&self.path, &normalized).map_err(|err| {
            i18n::tf("SaveSettingsFailed", &[&err.to_string()])
        })?;
        self.current = normalized.clone();
        Ok(normalized)
    }
}

pub fn default_settings_path() -> PathBuf {
    if let Ok(over) = std::env::var("PEEK_SETTINGS_PATH") {
        if !over.is_empty() {
            return PathBuf::from(over);
        }
    }
    logutil::app_data_dir().join("settings.json")
}

fn load_settings(path: &Path) -> AppSettings {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(_) => return AppSettings::default(),
    };
    match parse_settings(&text) {
        Ok((settings, rewrote)) => {
            if rewrote {
                if let Err(err) = write_file(path, &settings) {
                    logutil::warn(&format!("failed to rewrite upgraded settings: {err}"));
                }
            }
            settings
        }
        Err(err) => {
            logutil::warn(&format!("failed to read settings, using defaults: {path:?}: {err}"));
            AppSettings::default()
        }
    }
}

fn parse_settings(text: &str) -> Result<(AppSettings, bool), String> {
    let value: Value = serde_json::from_str(text).map_err(|err| err.to_string())?;
    let Value::Object(loaded_map) = &value else {
        return Err("settings root must be an object".to_string());
    };
    let mut base = serde_json::to_value(AppSettings::default()).map_err(|err| err.to_string())?;
    if let Value::Object(base_map) = &mut base {
        for (key, item) in loaded_map {
            base_map.insert(key.clone(), item.clone());
        }
    }
    let mut loaded: AppSettings = serde_json::from_value(base).map_err(|err| err.to_string())?;
    if !loaded_map.contains_key("SettingsVersion") {
        loaded.settings_version = 1;
    }
    let before = loaded.settings_version;
    let upgraded = Limits::normalize(&Limits::migrate(loaded));
    let changed = upgraded.settings_version != before;
    Ok((upgraded, changed))
}

fn write_file(path: &Path, settings: &AppSettings) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let temp = path.with_extension("json.tmp");
    let json = serde_json::to_string_pretty(settings).map_err(std::io::Error::other)?;
    fs::write(&temp, json)?;
    replace_file(&temp, path)?;
    Ok(())
}

fn replace_file(from: &Path, to: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH};
    use windows::core::PCWSTR;

    let from_w: Vec<u16> = from.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    let to_w: Vec<u16> = to.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    unsafe {
        MoveFileExW(
            PCWSTR(from_w.as_ptr()),
            PCWSTR(to_w.as_ptr()),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
        .map_err(|err| std::io::Error::other(err.to_string()))?;
    }
    Ok(())
}

fn de_i32<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<i32, D::Error> {
    Ok(de_f64(deserializer)?.round() as i32)
}

fn de_i64<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<i64, D::Error> {
    Ok(de_f64(deserializer)?.round() as i64)
}

fn de_f64<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<f64, D::Error> {
    let value = Value::deserialize(deserializer)?;
    match value {
        Value::Number(n) => n
            .as_f64()
            .ok_or_else(|| serde::de::Error::custom("invalid number")),
        Value::String(s) => s
            .parse::<f64>()
            .map_err(|_| serde::de::Error::custom("invalid numeric string")),
        other => Err(serde::de::Error::custom(format!("expected number, got {other}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_clamps_without_mutating_input() {
        let input = AppSettings {
            hover_delay_ms: 5,
            image_max_dimension: 99_999,
            text_font_family: " ".to_string(),
            language: "unknown".to_string(),
            ..AppSettings::default()
        };
        let normalized = Limits::normalize(&input);
        assert_eq!(normalized.hover_delay_ms, 100);
        assert_eq!(normalized.image_max_dimension, 4096);
        assert_eq!(normalized.text_font_family, AppSettings::default().text_font_family);
        assert_eq!(normalized.language, AppSettings::default().language);
        assert_eq!(input.hover_delay_ms, 5);
        assert_eq!(input.image_max_dimension, 99_999);
    }

    #[test]
    fn migrate_version_one_updates_old_defaults_and_keeps_custom_values() {
        let old = AppSettings {
            settings_version: 1,
            center_window: true,
            fade_in_duration_ms: 150,
            fade_out_duration_ms: 100,
            hover_delay_ms: 500,
            auto_close_delay_ms: 600,
            ..AppSettings::default()
        };
        let migrated = Limits::migrate(old);
        assert!(!migrated.center_window);
        assert_eq!(migrated.fade_in_duration_ms, 60);
        assert_eq!(migrated.fade_out_duration_ms, 60);
        assert_eq!(migrated.hover_delay_ms, 400);
        assert_eq!(migrated.auto_close_delay_ms, 400);
        assert_eq!(migrated.settings_version, CURRENT_VERSION);
        assert!(migrated.show_quick_thumbnail);

        let custom = AppSettings {
            settings_version: 1,
            hover_delay_ms: 900,
            ..AppSettings::default()
        };
        assert_eq!(Limits::migrate(custom).hover_delay_ms, 900);
    }

    #[test]
    fn missing_file_returns_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let service = SettingsService::with_path(dir.path().join("settings.json"));
        assert_eq!(service.current().hover_delay_ms, AppSettings::default().hover_delay_ms);
        assert!(!service.path().exists());
    }

    #[test]
    fn unversioned_json_migrates_and_rewrites() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        fs::write(
            &path,
            r#"{
              "CenterWindow": true,
              "FadeInDurationMs": 150,
              "FadeOutDurationMs": 100,
              "HoverDelayMs": 500,
              "AutoCloseDelayMs": 600
            }"#,
        )
        .unwrap();
        let service = SettingsService::with_path(path.clone());
        assert!(!service.current().center_window);
        let saved: Value = serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap();
        assert_eq!(saved["SettingsVersion"], CURRENT_VERSION);
    }

    #[test]
    fn corrupt_json_returns_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        fs::write(&path, "{ definitely not json").unwrap();
        let service = SettingsService::with_path(path);
        assert_eq!(service.current().hover_delay_ms, AppSettings::default().hover_delay_ms);
    }

    #[test]
    fn save_normalizes_and_removes_temp_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let mut service = SettingsService::with_path(path.clone());
        let mut settings = service.current();
        settings.hover_delay_ms = 5;
        service.save(&settings).unwrap();
        assert_eq!(service.current().hover_delay_ms, 100);
        assert!(!path.with_extension("json.tmp").exists());
        let saved: Value = serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap();
        assert_eq!(saved["HoverDelayMs"], 100);
    }
}
