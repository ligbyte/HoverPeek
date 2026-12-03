use std::sync::OnceLock;

use egui::text::{LayoutJob, TextFormat};
use egui::{Color32, FontId};
use syntect::easy::HighlightLines;
use syntect::highlighting::{Style, ThemeSet};
use syntect::parsing::SyntaxSet;

use super::theme::Palette;

fn syntaxes() -> &'static SyntaxSet {
    static SET: OnceLock<SyntaxSet> = OnceLock::new();
    SET.get_or_init(SyntaxSet::load_defaults_newlines)
}

fn themes() -> &'static ThemeSet {
    static SET: OnceLock<ThemeSet> = OnceLock::new();
    SET.get_or_init(ThemeSet::load_defaults)
}

pub fn extension_key(ext: &str) -> Option<&'static str> {
    Some(match ext {
        ".cs" => "cs",
        ".c" | ".h" => "c",
        ".cpp" | ".hpp" | ".cc" | ".cxx" => "cpp",
        ".java" => "java",
        ".js" | ".jsx" | ".mjs" | ".cjs" | ".json" | ".jsonc" => "js",
        ".ts" | ".tsx" => "ts",
        ".py" => "py",
        ".php" => "php",
        ".xml" | ".xaml" | ".config" | ".csproj" | ".props" | ".targets" | ".slnx" | ".svg" => "xml",
        ".html" | ".htm" | ".vue" | ".svelte" => "html",
        ".css" | ".scss" | ".sass" | ".less" => "css",
        ".sql" => "sql",
        ".ps1" | ".psm1" => "ps1",
        ".sh" | ".bash" => "sh",
        ".rs" => "rs",
        ".go" => "go",
        ".rb" => "rb",
        ".lua" => "lua",
        ".yaml" | ".yml" => "yaml",
        ".toml" => "toml",
        ".md" | ".markdown" => "md",
        ".swift" => "swift",
        ".kt" => "kt",
        ".scala" => "scala",
        _ => return None,
    })
}

pub fn layout_lines(text: &str, ext: &str, font_size: f32, highlight: bool, palette: Palette) -> Vec<LayoutJob> {
    let font = FontId::monospace(font_size);
    let plain = TextFormat { font_id: font.clone(), color: Color32::from_rgb(0x1B, 0x1B, 0x1B), ..Default::default() };
    let number_fmt = TextFormat { font_id: font.clone(), color: palette.code_line, ..Default::default() };
    let syntax = extension_key(ext).and_then(|key| syntaxes().find_syntax_by_extension(key));
    let theme = themes().themes.get("InspiredGitHub");
    let mut highlighter = if highlight {
        syntax.zip(theme).map(|(syntax, theme)| HighlightLines::new(syntax, theme))
    } else {
        None
    };
    text.split('\n')
        .enumerate()
        .map(|(index, line)| {
            let mut job = LayoutJob::default();
            job.append(&format!("{:>4} ", index + 1), 0.0, number_fmt.clone());
            if let Some(highlighter) = highlighter.as_mut() {
                match highlighter.highlight_line(line, syntaxes()) {
                    Ok(ranges) => {
                        for (style, text) in ranges {
                            job.append(text, 0.0, format_from_style(style, &font));
                        }
                    }
                    Err(_) => job.append(line, 0.0, plain.clone()),
                }
            } else {
                job.append(line, 0.0, plain.clone());
            }
            job
        })
        .collect()
}

fn format_from_style(style: Style, font: &FontId) -> TextFormat {
    TextFormat {
        font_id: font.clone(),
        color: Color32::from_rgb(style.foreground.r, style.foreground.g, style.foreground.b),
        ..Default::default()
    }
}
