use std::sync::Arc;

use crate::imaging::DecodedImage;
use crate::settings::AppSettings;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreviewKind {
    Image,
    Archive,
    Video,
    Text,
    Folder,
    Unsupported,
    Error,
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub full_path: String,
    pub name: String,
    pub size: u64,
    pub is_directory: bool,
    pub is_image: bool,
    pub modified: String,
}

#[derive(Clone, Debug)]
pub struct PreviewResult {
    pub kind: PreviewKind,
    pub image: Option<DecodedImage>,
    pub gif_bytes: Option<Arc<[u8]>>,
    pub image_width: u32,
    pub image_height: u32,
    pub image_format: Option<String>,
    pub is_placeholder: bool,
    pub entries: Option<Arc<[Entry]>>,
    pub video_path: Option<String>,
    pub text: Option<Arc<str>>,
    pub text_encoding: Option<String>,
    pub file_extension: Option<String>,
    pub is_markdown: bool,
    pub is_truncated: bool,
    pub source_path: Option<String>,
    pub file_size: u64,
    pub error_message: Option<String>,
    pub error_detail: Option<String>,
}

impl PreviewResult {
    pub fn unsupported(path: impl Into<String>) -> Self {
        Self {
            kind: PreviewKind::Unsupported,
            source_path: Some(path.into()),
            ..Self::empty()
        }
    }

    pub fn from_error(path: impl Into<String>, message: impl Into<String>, detail: impl Into<String>) -> Self {
        let message = message.into();
        let detail = detail.into();
        Self {
            kind: PreviewKind::Error,
            source_path: Some(path.into()),
            error_message: Some(message),
            error_detail: Some(detail),
            ..Self::empty()
        }
    }

    pub fn empty() -> Self {
        Self {
            kind: PreviewKind::Unsupported,
            image: None,
            gif_bytes: None,
            image_width: 0,
            image_height: 0,
            image_format: None,
            is_placeholder: false,
            entries: None,
            video_path: None,
            text: None,
            text_encoding: None,
            file_extension: None,
            is_markdown: false,
            is_truncated: false,
            source_path: None,
            file_size: 0,
            error_message: None,
            error_detail: None,
        }
    }

    pub fn cost(&self) -> u64 {
        1024
            + self.image.as_ref().map(|i| i.byte_count()).unwrap_or(0)
            + self.gif_bytes.as_ref().map(|b| b.len() as u64).unwrap_or(0)
            + 2 * (self.text.as_ref().map(|t| t.len() as u64).unwrap_or(0))
            + 256 * self.entries.as_ref().map(|e| e.len() as u64).unwrap_or(0)
    }
}

#[derive(Clone, Debug)]
pub struct PreviewRequest {
    pub path: String,
    pub max_image_pixels: u32,
    pub dpi_scale: f64,
    pub animate_gif: bool,
    pub text_max_bytes: u64,
    pub text_max_lines: u32,
    pub render_markdown: bool,
}

#[derive(Clone, Debug)]
pub struct PreviewOptions {
    pub max_image_logical_pixels: u32,
    pub animate_gif: bool,
    pub text_max_bytes: u64,
    pub text_max_lines: u32,
    pub render_markdown: bool,
    pub show_quick_thumbnail: bool,
}

impl PreviewOptions {
    pub fn from_settings(settings: &AppSettings) -> Self {
        Self {
            max_image_logical_pixels: settings.image_max_dimension.max(1) as u32,
            animate_gif: settings.enable_gif_animation,
            text_max_bytes: (settings.text_max_file_size_mb.max(1) as u64) * 1024 * 1024,
            text_max_lines: settings.text_max_lines.max(1) as u32,
            render_markdown: settings.enable_markdown_rendering,
            show_quick_thumbnail: settings.show_quick_thumbnail,
        }
    }
}

pub fn image_extensions_raster() -> &'static [&'static str] {
    &[
        ".jpg", ".jpeg", ".jfif", ".png", ".gif", ".bmp", ".webp", ".ico", ".tiff", ".tif", ".avif",
        ".heic", ".heif", ".wbmp",
    ]
}

pub fn archive_image_extensions() -> &'static [&'static str] {
    &[".jpg", ".jpeg", ".jfif", ".png", ".gif", ".bmp", ".webp", ".ico", ".tiff", ".tif"]
}

pub fn folder_image_extensions() -> &'static [&'static str] {
    &[
        ".jpg", ".jpeg", ".png", ".gif", ".bmp", ".webp", ".ico", ".tiff", ".tif", ".svg", ".avif",
    ]
}

pub trait ThumbnailSource: Send + Sync {
    fn get(&self, path: &str, max_pixels: u32, cache_only: bool) -> Option<DecodedImage>;
}

pub fn has_ext(path: &str, extensions: &[&str]) -> bool {
    let lower = path.to_ascii_lowercase();
    extensions.iter().any(|ext| lower.ends_with(ext))
}
