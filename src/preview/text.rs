use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::sync::Arc;

use super::model::{PreviewKind, PreviewRequest, PreviewResult};
use crate::textutil::{self, MAX_LINE_CHARS};

const EXTENSIONS: &[&str] = &[
    ".txt", ".md", ".markdown", ".log", ".rst", ".nfo", ".cs", ".py", ".js", ".mjs", ".cjs", ".ts",
    ".jsx", ".tsx", ".java", ".go", ".rs", ".c", ".cpp", ".h", ".hpp", ".rb", ".php", ".swift",
    ".kt", ".scala", ".lua", ".sql", ".gd", ".json", ".jsonc", ".xml", ".yaml", ".yml", ".toml",
    ".config", ".ini", ".env", ".properties", ".editorconfig", ".gitignore", ".html", ".htm",
    ".css", ".scss", ".sass", ".less", ".vue", ".svelte", ".csv", ".tsv", ".sh", ".bash", ".bat",
    ".ps1", ".psm1", ".cmd", ".csproj", ".sln", ".slnx", ".props", ".targets", ".xaml",
];

pub struct TextPreview;

impl TextPreview {
    pub fn can_handle(path: &str) -> bool {
        let ext = textutil::extension(Path::new(path));
        EXTENSIONS.contains(&ext.as_str())
    }

    pub fn generate(request: &PreviewRequest) -> PreviewResult {
        match read(request) {
            Ok(result) => result,
            Err(err) => PreviewResult::from_error(&request.path, err, String::new()),
        }
    }
}

fn read(request: &PreviewRequest) -> Result<PreviewResult, String> {
    let meta = std::fs::metadata(&request.path).map_err(|err| err.to_string())?;
    let file_size = meta.len();
    let byte_limit = file_size.min(request.text_max_bytes.max(1024));
    let truncated_by_size = file_size > byte_limit;
    let mut file = File::open(&request.path).map_err(|err| err.to_string())?;
    let mut buffer = vec![0u8; byte_limit as usize];
    let n = file.read(&mut buffer).map_err(|err| err.to_string())?;
    buffer.truncate(n);
    if textutil::looks_binary(&buffer) {
        return Ok(PreviewResult::unsupported(&request.path));
    }
    let decoded = textutil::decode(&buffer, truncated_by_size);
    let total_lines = textutil::count_lines(&decoded.text);
    let (mut content, truncated_by_lines) = textutil::limit_lines(&decoded.text, request.text_max_lines as usize);
    let extension = textutil::extension(Path::new(&request.path));
    let mut is_markdown = request.render_markdown && matches!(extension.as_str(), ".md" | ".markdown");
    let mut truncated_by_line_length = false;
    if !is_markdown {
        let (limited, cut) = textutil::limit_line_length(&content, MAX_LINE_CHARS);
        content = limited;
        truncated_by_line_length = cut;
    }
    if is_markdown {
        // pulldown-cmark accepts any UTF-8; a broken document still renders as text in the UI.
        let mut scratch = String::new();
        for event in pulldown_cmark::Parser::new(&content) {
            let _ = event;
            scratch.push(' ');
            if scratch.len() > 16 {
                break;
            }
        }
        if content.contains('\0') {
            is_markdown = false;
        }
    }
    let truncated = truncated_by_size || truncated_by_lines || truncated_by_line_length;
    if truncated {
        content.push_str("\n\n");
        content.push_str(&textutil::truncation_note(
            truncated_by_lines,
            truncated_by_line_length,
            truncated_by_size,
            request.text_max_lines as usize,
            total_lines,
            byte_limit,
            file_size,
        ));
    }
    Ok(PreviewResult {
        kind: PreviewKind::Text,
        text: Some(Arc::from(content)),
        text_encoding: Some(decoded.encoding_name),
        file_extension: Some(extension),
        is_markdown,
        is_truncated: truncated,
        source_path: Some(request.path.clone()),
        file_size,
        ..PreviewResult::empty()
    })
}
