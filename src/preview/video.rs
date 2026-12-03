use std::path::Path;

use super::model::{PreviewKind, PreviewRequest, PreviewResult};
use crate::i18n;

const EXTENSIONS: &[&str] = &[
    ".mp4", ".avi", ".mkv", ".mov", ".webm", ".wmv", ".flv", ".mpeg", ".mpg", ".ts", ".m4v", ".3gp",
    ".ogv", ".vob",
];

pub struct VideoPreview;

impl VideoPreview {
    pub fn can_handle(path: &str) -> bool {
        let lower = path.to_ascii_lowercase();
        EXTENSIONS.iter().any(|ext| lower.ends_with(ext))
    }

    pub fn generate(request: &PreviewRequest) -> PreviewResult {
        let path = Path::new(&request.path);
        let meta = match std::fs::metadata(path) {
            Ok(meta) if meta.is_file() => meta,
            Ok(_) => {
                return PreviewResult::from_error(
                    &request.path,
                    i18n::tf("FileNotFound", &[&request.path]),
                    String::new(),
                );
            }
            Err(err) => {
                return PreviewResult::from_error(
                    &request.path,
                    i18n::tf("FileNotFound", &[&request.path]),
                    err.to_string(),
                );
            }
        };
        PreviewResult {
            kind: PreviewKind::Video,
            video_path: Some(request.path.clone()),
            source_path: Some(request.path.clone()),
            file_size: meta.len(),
            ..PreviewResult::empty()
        }
    }
}
