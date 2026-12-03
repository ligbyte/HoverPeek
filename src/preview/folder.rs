use std::fs;
use std::path::Path;
use std::sync::Arc;

use super::model::{Entry, PreviewKind, PreviewRequest, PreviewResult, folder_image_extensions, has_ext};

const MAX_ENTRIES: usize = 500;

pub struct FolderPreview;

impl FolderPreview {
    pub fn can_handle(path: &str) -> bool {
        Path::new(path).is_dir()
    }

    pub fn generate(request: &PreviewRequest) -> PreviewResult {
        match list(&request.path) {
            Ok(entries) => PreviewResult {
                kind: PreviewKind::Folder,
                entries: Some(Arc::from(entries)),
                source_path: Some(request.path.clone()),
                ..PreviewResult::empty()
            },
            Err(err) => PreviewResult::from_error(&request.path, err, String::new()),
        }
    }
}

fn list(path: &str) -> Result<Vec<Entry>, String> {
    let mut items: Vec<_> = fs::read_dir(path).map_err(|err| err.to_string())?.filter_map(|e| e.ok()).collect();
    items.sort_by(|a, b| {
        let ad = a.file_type().map(|t| t.is_dir()).unwrap_or(false);
        let bd = b.file_type().map(|t| t.is_dir()).unwrap_or(false);
        bd.cmp(&ad).then_with(|| {
            a.file_name()
                .to_string_lossy()
                .to_lowercase()
                .cmp(&b.file_name().to_string_lossy().to_lowercase())
        })
    });
    let mut entries = Vec::new();
    for item in items.into_iter().take(MAX_ENTRIES) {
        let meta = item.metadata().map_err(|err| err.to_string())?;
        let is_dir = meta.is_dir();
        let full = item.path();
        let name = item.file_name().to_string_lossy().to_string();
        let modified = meta.modified().ok().map(format_time).unwrap_or_default();
        entries.push(Entry {
            is_image: !is_dir && has_ext(&full.to_string_lossy(), folder_image_extensions()),
            full_path: full.to_string_lossy().to_string(),
            name,
            size: if is_dir { 0 } else { meta.len() },
            is_directory: is_dir,
            modified,
        });
    }
    Ok(entries)
}

pub fn format_time(time: std::time::SystemTime) -> String {
    let dt: chrono::DateTime<chrono::Local> = time.into();
    dt.format("%Y-%m-%d %H:%M").to_string()
}
