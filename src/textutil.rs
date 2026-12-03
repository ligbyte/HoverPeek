use std::path::Path;

use encoding_rs::Encoding;

use crate::i18n;

pub const MAX_LINE_CHARS: usize = 2000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecodedText {
    pub text: String,
    pub encoding_name: String,
}

pub fn decode(bytes: &[u8], truncated: bool) -> DecodedText {
    decode_with(bytes, truncated, i18n::system_ansi_encoding())
}

fn decode_with(mut bytes: &[u8], truncated: bool, ansi: &'static Encoding) -> DecodedText {
    if truncated {
        bytes = &bytes[..utf8_safe_length(bytes)];
    }
    if let Some(decoded) = try_bom(bytes) {
        return decoded;
    }
    if let Ok(text) = std::str::from_utf8(bytes) {
        return DecodedText {
            text: text.to_string(),
            encoding_name: "UTF-8".to_string(),
        };
    }
    let candidates = [ansi, encoding_rs::GBK, encoding_rs::BIG5];
    for enc in candidates {
        if let Some(text) = try_strict(enc, bytes) {
            return DecodedText {
                text,
                encoding_name: enc.name().to_string(),
            };
        }
    }
    let (text, _, _) = ansi.decode(bytes);
    DecodedText {
        text: text.into_owned(),
        encoding_name: ansi.name().to_string(),
    }
}

pub fn utf8_safe_length(bytes: &[u8]) -> usize {
    let max = bytes.len().min(3);
    for back in 1..=max {
        let b = bytes[bytes.len() - back];
        if b & 0b1100_0000 == 0b1000_0000 {
            continue;
        }
        let expected = if b & 0b1110_0000 == 0b1100_0000 {
            2
        } else if b & 0b1111_0000 == 0b1110_0000 {
            3
        } else if b & 0b1111_1000 == 0b1111_0000 {
            4
        } else {
            1
        };
        return if expected > back {
            bytes.len() - back
        } else {
            bytes.len()
        };
    }
    bytes.len()
}

fn try_bom(bytes: &[u8]) -> Option<DecodedText> {
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        let text = decode_lossy(encoding_rs::UTF_8, &bytes[3..]);
        return Some(DecodedText { text, encoding_name: "UTF-8 BOM".to_string() });
    }
    if bytes.starts_with(&[0xFF, 0xFE, 0x00, 0x00]) {
        return Some(DecodedText {
            text: decode_utf32(&bytes[4..], true),
            encoding_name: "UTF-32 LE".to_string(),
        });
    }
    if bytes.starts_with(&[0xFF, 0xFE]) {
        return Some(DecodedText {
            text: decode_utf16(&bytes[2..], true),
            encoding_name: "UTF-16 LE".to_string(),
        });
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        return Some(DecodedText {
            text: decode_utf16(&bytes[2..], false),
            encoding_name: "UTF-16 BE".to_string(),
        });
    }
    None
}

fn try_strict(enc: &'static Encoding, bytes: &[u8]) -> Option<String> {
    let (text, _, had_errors) = enc.decode(bytes);
    if had_errors {
        None
    } else {
        Some(text.into_owned())
    }
}

fn decode_lossy(enc: &'static Encoding, bytes: &[u8]) -> String {
    let (text, _, _) = enc.decode(bytes);
    text.into_owned()
}

fn decode_utf16(bytes: &[u8], little: bool) -> String {
    let units: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|c| if little { u16::from_le_bytes([c[0], c[1]]) } else { u16::from_be_bytes([c[0], c[1]]) })
        .collect();
    String::from_utf16_lossy(&units)
}

fn decode_utf32(bytes: &[u8], little: bool) -> String {
    let chars = bytes.chunks_exact(4).filter_map(|c| {
        let value = if little {
            u32::from_le_bytes([c[0], c[1], c[2], c[3]])
        } else {
            u32::from_be_bytes([c[0], c[1], c[2], c[3]])
        };
        char::from_u32(value)
    });
    chars.collect()
}

pub fn looks_binary(bytes: &[u8]) -> bool {
    if bytes.starts_with(&[0xFF, 0xFE]) || bytes.starts_with(&[0xFE, 0xFF]) {
        return false;
    }
    bytes.iter().take(8192).any(|b| *b == 0)
}

pub fn limit_lines(text: &str, max_lines: usize) -> (String, bool) {
    if max_lines == 0 {
        return (text.to_string(), false);
    }
    let bytes = text.as_bytes();
    let mut index = None;
    for _ in 0..max_lines {
        let start = index.map(|i| i + 1).unwrap_or(0);
        match bytes[start..].iter().position(|b| *b == b'\n') {
            Some(pos) => index = Some(start + pos),
            None => return (text.to_string(), false),
        }
    }
    let index = index.unwrap();
    if index + 1 >= text.len() {
        (text.to_string(), false)
    } else {
        (text[..index].to_string(), true)
    }
}

pub fn limit_line_length(text: &str, max_chars: usize) -> (String, bool) {
    if max_chars == 0 || text.chars().count() <= max_chars && !text.contains('\n') {
        // Still need to scan lines; a short total can contain a long line only if no newline.
    }
    if max_chars == 0 {
        return (text.to_string(), false);
    }
    let mut cut = false;
    let mut out = String::with_capacity(text.len());
    for (i, line) in text.split('\n').enumerate() {
        if i > 0 {
            out.push('\n');
        }
        let count = line.chars().count();
        if count > max_chars {
            out.extend(line.chars().take(max_chars));
            out.push_str(" …");
            cut = true;
        } else {
            out.push_str(line);
        }
    }
    if cut { (out, true) } else { (text.to_string(), false) }
}

pub fn count_lines(text: &str) -> usize {
    if text.is_empty() {
        1
    } else {
        text.bytes().filter(|b| *b == b'\n').count() + 1
    }
}

pub fn format_bytes(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0)).replace(".0 ", " ")
    } else if bytes >= 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0).replace(".0 ", " ")
    } else {
        format!("{bytes} B")
    }
}

/// File size used in the preview header: 0 B, 1.5 KB, 2 MB.
pub fn format_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut len = bytes as f64;
    let mut order = 0;
    while len >= 1024.0 && order < UNITS.len() - 1 {
        order += 1;
        len /= 1024.0;
    }
    if order == 0 {
        format!("{bytes} B")
    } else {
        let text = format!("{len:.1}");
        let text = text.trim_end_matches('0').trim_end_matches('.');
        format!("{text} {}", UNITS[order])
    }
}

pub fn extension(path: &Path) -> String {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| format!(".{}", e.to_ascii_lowercase()))
        .unwrap_or_default()
}

pub fn truncation_note(
    by_lines: bool,
    by_line_length: bool,
    by_size: bool,
    max_lines: usize,
    total_lines: usize,
    loaded_bytes: u64,
    file_size: u64,
) -> String {
    let mut notes = Vec::new();
    if by_lines {
        notes.push(i18n::tf(
            "TruncatedMessage",
            &[&max_lines.to_string(), &total_lines.to_string()],
        ));
    }
    if by_line_length {
        notes.push(i18n::tf("TruncatedLongLines", &[&MAX_LINE_CHARS.to_string()]));
    }
    if by_size {
        notes.push(i18n::tf(
            "TruncatedBySize",
            &[&format_bytes(loaded_bytes), &format_bytes(file_size)],
        ));
    }
    notes.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf8_round_trips_chinese() {
        let text = "中文測試";
        let result = decode(text.as_bytes(), false);
        assert_eq!(result.encoding_name, "UTF-8");
        assert_eq!(result.text, text);
    }

    #[test]
    fn utf8_bom_is_removed() {
        let mut bytes = vec![0xEF, 0xBB, 0xBF];
        bytes.extend("中文".as_bytes());
        let result = decode(&bytes, false);
        assert_eq!(result.encoding_name, "UTF-8 BOM");
        assert_eq!(result.text, "中文");
        assert!(!result.text.contains('\u{feff}'));
    }

    #[test]
    fn utf16_le_bom() {
        let mut bytes = vec![0xFF, 0xFE];
        bytes.extend("中文".encode_utf16().flat_map(|u| u.to_le_bytes()));
        let result = decode(&bytes, false);
        assert_eq!(result.encoding_name, "UTF-16 LE");
        assert_eq!(result.text, "中文");
    }

    #[test]
    fn big5_round_trips() {
        let text = "中文測試";
        let (encoded, _, _) = encoding_rs::BIG5.encode(text);
        let result = decode_with(&encoded, false, encoding_rs::BIG5);
        assert_eq!(result.encoding_name, "Big5");
        assert_eq!(result.text, text);
    }

    #[test]
    fn gbk_round_trips() {
        let text = "中文测试";
        let (encoded, _, _) = encoding_rs::GBK.encode(text);
        let result = decode_with(&encoded, false, encoding_rs::GBK);
        assert_eq!(result.encoding_name, "GBK");
        assert_eq!(result.text, text);
    }

    #[test]
    fn truncated_utf8_drops_incomplete_character() {
        let complete = "中文測".as_bytes();
        let cut = &complete[..complete.len() - 1];
        let result = decode(cut, true);
        assert_eq!(result.encoding_name, "UTF-8");
        assert_eq!(result.text, "中文");
        assert!(!result.text.contains('\u{fffd}'));
    }

    #[test]
    fn utf8_safe_length_keeps_complete_text() {
        let bytes = "A中".as_bytes();
        assert_eq!(utf8_safe_length(bytes), bytes.len());
    }

    #[test]
    fn utf8_safe_length_trims_partial_three_byte_char() {
        let bytes = "中".as_bytes();
        assert_eq!(bytes.len(), 3);
        assert_eq!(utf8_safe_length(&bytes[..1]), 0);
        assert_eq!(utf8_safe_length(&bytes[..2]), 0);
    }

    #[test]
    fn limit_lines_stops_at_the_requested_line() {
        let (text, truncated) = limit_lines("a\nb\nc\n", 2);
        assert!(truncated);
        assert_eq!(text, "a\nb");
    }

    #[test]
    fn limit_line_length_marks_only_long_lines() {
        let (text, truncated) = limit_line_length(&format!("{}\nshort", "x".repeat(20)), 8);
        assert!(truncated);
        assert!(text.starts_with("xxxxxxxx …"));
        assert!(text.ends_with("short"));
    }

    #[test]
    fn nul_marks_binary_but_utf16_bom_does_not() {
        assert!(looks_binary(&[b'a', 0, b'b']));
        assert!(!looks_binary(&[0xFF, 0xFE, 0, b'A']));
    }
}
