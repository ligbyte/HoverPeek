use egui::{Color32, FontId, RichText, Ui};
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

use super::theme::Palette;

/// Render GitHub-flavored Markdown with egui widgets. Scripts are never executed.
pub fn show(ui: &mut Ui, markdown: &str, palette: Palette, dark: bool) {
    let mut options = Options::empty();
    options.insert(Options::ENABLE_TABLES);
    options.insert(Options::ENABLE_STRIKETHROUGH);
    options.insert(Options::ENABLE_TASKLISTS);
    let parser = Parser::new_ext(markdown, options);
    let mut text = String::new();
    let mut list_index = 0u64;
    let mut in_code = false;
    let mut code = String::new();
    let mut code_lang = String::new();
    let mut bold = false;
    let mut italic = false;
    let mut strike = false;
    let mut heading = 0u8;
    let mut in_item = false;
    let mut table_row: Vec<String> = Vec::new();
    let mut table: Vec<Vec<String>> = Vec::new();
    let mut in_cell = false;

    let flush_text = |ui: &mut Ui, text: &mut String, heading: u8, bold: bool, italic: bool, strike: bool, in_item: bool, list_index: u64| {
        if text.trim().is_empty() {
            text.clear();
            return;
        }
        let mut rich = RichText::new(text.clone()).color(if dark { palette.text } else { Color32::from_rgb(0x1B, 0x1B, 0x1B) });
        if heading > 0 {
            rich = rich.size(match heading { 1 => 22.0, 2 => 18.0, _ => 16.0 }).strong();
        }
        if bold { rich = rich.strong(); }
        if italic { rich = rich.italics(); }
        if strike { rich = rich.strikethrough(); }
        if in_item {
            let marker = if list_index > 0 { format!("{list_index}. ") } else { "• ".into() };
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(marker).color(palette.text_secondary));
                ui.label(rich);
            });
        } else {
            ui.label(rich);
        }
        text.clear();
    };

    for event in parser {
        match event {
            Event::Start(Tag::Heading { level, .. }) => heading = level as u8,
            Event::End(TagEnd::Heading(_)) => {
                flush_text(ui, &mut text, heading, true, italic, strike, false, 0);
                heading = 0;
            }
            Event::Start(Tag::Paragraph) => {}
            Event::End(TagEnd::Paragraph) => flush_text(ui, &mut text, heading, bold, italic, strike, in_item, list_index),
            Event::Start(Tag::Emphasis) => italic = true,
            Event::End(TagEnd::Emphasis) => italic = false,
            Event::Start(Tag::Strong) => bold = true,
            Event::End(TagEnd::Strong) => bold = false,
            Event::Start(Tag::Strikethrough) => strike = true,
            Event::End(TagEnd::Strikethrough) => strike = false,
            Event::Start(Tag::List(start)) => list_index = start.unwrap_or(0),
            Event::End(TagEnd::List(_)) => list_index = 0,
            Event::Start(Tag::Item) => in_item = true,
            Event::End(TagEnd::Item) => {
                flush_text(ui, &mut text, 0, bold, italic, strike, true, list_index);
                in_item = false;
                if list_index > 0 { list_index += 1; }
            }
            Event::Start(Tag::CodeBlock(kind)) => {
                in_code = true;
                code.clear();
                code_lang = match kind {
                    pulldown_cmark::CodeBlockKind::Fenced(lang) => lang.to_string(),
                    pulldown_cmark::CodeBlockKind::Indented => String::new(),
                };
            }
            Event::End(TagEnd::CodeBlock) => {
                let block = egui::Frame::new().fill(palette.code_bg).corner_radius(5.0).inner_margin(8.0);
                block.show(ui, |ui| {
                    ui.label(RichText::new(code.trim_end()).font(FontId::monospace(13.0)).color(Color32::from_rgb(0x1B, 0x1B, 0x1B)));
                    if !code_lang.is_empty() {
                        ui.label(RichText::new(&code_lang).size(10.0).color(palette.code_line));
                    }
                });
                in_code = false;
            }
            Event::Start(Tag::BlockQuote(_)) => {}
            Event::End(TagEnd::BlockQuote(_)) => flush_text(ui, &mut text, 0, false, true, strike, false, 0),
            Event::Start(Tag::Link { dest_url, .. }) => text.push_str(&dest_url),
            Event::End(TagEnd::Link) => {}
            Event::Start(Tag::Image { dest_url, .. }) => text.push_str(&format!("[{dest_url}]")),
            Event::End(TagEnd::Image) => {}
            Event::Start(Tag::Table(_)) => table.clear(),
            Event::End(TagEnd::Table) => {
                egui::Grid::new(ui.scope_id().with("md-table")).striped(true).show(ui, |ui| {
                    for row in &table {
                        for cell in row {
                            ui.label(cell);
                        }
                        ui.end_row();
                    }
                });
            }
            Event::Start(Tag::TableRow) => table_row.clear(),
            Event::End(TagEnd::TableRow) => table.push(std::mem::take(&mut table_row)),
            Event::Start(Tag::TableCell) => in_cell = true,
            Event::End(TagEnd::TableCell) => {
                table_row.push(std::mem::take(&mut text));
                in_cell = false;
            }
            Event::Rule => {
                ui.separator();
            }
            Event::SoftBreak | Event::HardBreak => text.push(' '),
            Event::Code(code) => text.push_str(&code),
            Event::Text(value) => {
                if in_code {
                    code.push_str(&value);
                } else if in_cell {
                    text.push_str(&value);
                } else {
                    text.push_str(&value);
                }
            }
            Event::Html(_) | Event::InlineHtml(_) => {}
            _ => {}
        }
    }
    flush_text(ui, &mut text, heading, bold, italic, strike, in_item, list_index);
}
