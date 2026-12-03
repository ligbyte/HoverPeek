use std::fs::File;
use std::io::{BufReader, Cursor, Read};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use image::{DynamicImage, ImageReader, RgbaImage};

use super::math::fit_within;
use crate::i18n;

#[derive(Clone, Debug)]
pub struct DecodedImage {
    /// Identity of this pixel buffer. Clones share it; a new decode never reuses it.
    pub id: u64,
    pub width: u32,
    pub height: u32,
    pub rgba: Arc<[u8]>,
    pub source_width: u32,
    pub source_height: u32,
    pub format: Option<String>,
}

fn next_image_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

impl DecodedImage {
    pub fn from_rgba(image: RgbaImage, source_width: u32, source_height: u32, format: Option<String>) -> Self {
        let (width, height) = image.dimensions();
        Self::from_raw(width, height, Arc::from(image.into_raw()), source_width, source_height, format)
    }

    pub fn from_raw(
        width: u32,
        height: u32,
        rgba: Arc<[u8]>,
        source_width: u32,
        source_height: u32,
        format: Option<String>,
    ) -> Self {
        Self {
            id: next_image_id(),
            width,
            height,
            rgba,
            source_width,
            source_height,
            format,
        }
    }

    pub fn byte_count(&self) -> u64 {
        self.rgba.len() as u64
    }
}

pub fn is_gif(header: &[u8]) -> bool {
    header.len() >= 6
        && header[0] == b'G'
        && header[1] == b'I'
        && header[2] == b'F'
        && header[3] == b'8'
        && (header[4] == b'7' || header[4] == b'9')
        && header[5] == b'a'
}

pub fn decode_path(path: &Path, max_pixels: u32) -> Result<DecodedImage, String> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if matches!(ext.as_str(), "jpg" | "jpeg" | "jfif") {
        if let Ok(image) = decode_jpeg_file(path, max_pixels) {
            return Ok(image);
        }
    }
    let file = File::open(path).map_err(|err| err.to_string())?;
    let reader = ImageReader::new(BufReader::new(file))
        .with_guessed_format()
        .map_err(|err| err.to_string())?;
    let format = reader.format().map(|f| format!("{f:?}").to_uppercase());
    let image = reader.decode().map_err(|err| err.to_string())?;
    let orientation = if matches!(ext.as_str(), "jpg" | "jpeg" | "jfif") {
        jpeg_orientation(path)
    } else {
        1
    };
    finish(image, orientation, max_pixels, format)
}

pub fn decode_bytes(bytes: &[u8], max_pixels: u32, format_hint: Option<&str>) -> Result<DecodedImage, String> {
    if bytes.is_empty() {
        return Err(i18n::t("FileEmpty"));
    }
    if is_jpeg(bytes) {
        if let Ok(image) = decode_jpeg_bytes(bytes, max_pixels) {
            return Ok(image);
        }
    }
    let reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|err| err.to_string())?;
    let format = reader
        .format()
        .map(|f| format!("{f:?}").to_uppercase())
        .or_else(|| format_hint.map(|s| s.to_string()));
    let image = reader.decode().map_err(|err| err.to_string())?;
    let orientation = if is_jpeg(bytes) { jpeg_orientation_bytes(bytes) } else { 1 };
    finish(image, orientation, max_pixels, format)
}

fn finish(image: DynamicImage, orientation: u32, max_pixels: u32, format: Option<String>) -> Result<DecodedImage, String> {
    let oriented = apply_orientation(image, orientation);
    let (source_width, source_height) = (oriented.width(), oriented.height());
    let (width, height) = fit_within(source_width, source_height, max_pixels.max(1))
        .ok_or_else(|| i18n::t("CannotDecodeImage"))?;
    let rgba = if width == source_width && height == source_height {
        oriented.to_rgba8()
    } else {
        image::imageops::resize(&oriented, width, height, image::imageops::FilterType::Triangle)
    };
    Ok(DecodedImage::from_rgba(rgba, source_width, source_height, format))
}

pub fn apply_orientation(image: DynamicImage, orientation: u32) -> DynamicImage {
    match orientation {
        2 => DynamicImage::ImageRgba8(image::imageops::flip_horizontal(&image.to_rgba8())),
        3 => DynamicImage::ImageRgba8(image::imageops::rotate180(&image.to_rgba8())),
        4 => DynamicImage::ImageRgba8(image::imageops::flip_vertical(&image.to_rgba8())),
        5 => {
            let flipped = image::imageops::flip_horizontal(&image.to_rgba8());
            DynamicImage::ImageRgba8(image::imageops::rotate270(&flipped))
        }
        6 => DynamicImage::ImageRgba8(image::imageops::rotate90(&image.to_rgba8())),
        7 => {
            let flipped = image::imageops::flip_horizontal(&image.to_rgba8());
            DynamicImage::ImageRgba8(image::imageops::rotate90(&flipped))
        }
        8 => DynamicImage::ImageRgba8(image::imageops::rotate270(&image.to_rgba8())),
        _ => image,
    }
}

fn decode_jpeg_file(path: &Path, max_pixels: u32) -> Result<DecodedImage, String> {
    let file = File::open(path).map_err(|err| err.to_string())?;
    let orientation = jpeg_orientation(path);
    decode_jpeg_reader(BufReader::new(file), orientation, max_pixels)
}

fn decode_jpeg_bytes(bytes: &[u8], max_pixels: u32) -> Result<DecodedImage, String> {
    let orientation = jpeg_orientation_bytes(bytes);
    decode_jpeg_reader(Cursor::new(bytes), orientation, max_pixels)
}

fn decode_jpeg_reader<R: Read>(reader: R, orientation: u32, max_pixels: u32) -> Result<DecodedImage, String> {
    let mut decoder = jpeg_decoder::Decoder::new(reader);
    decoder.read_info().map_err(|err| err.to_string())?;
    let info = decoder.info().ok_or_else(|| i18n::t("FileTooSmallHeader"))?;
    let (target_w, target_h) = oriented_target(info.width as u32, info.height as u32, orientation, max_pixels);
    let _ = decoder.scale(target_w.max(1) as u16, target_h.max(1) as u16);
    let pixels = decoder.decode().map_err(|err| err.to_string())?;
    let info = decoder.info().ok_or_else(|| i18n::t("SKBitmapDecodeNull"))?;
    let image = match info.pixel_format {
        jpeg_decoder::PixelFormat::L8 => image::GrayImage::from_raw(info.width as u32, info.height as u32, pixels)
            .map(DynamicImage::ImageLuma8),
        jpeg_decoder::PixelFormat::RGB24 => image::RgbImage::from_raw(info.width as u32, info.height as u32, pixels)
            .map(DynamicImage::ImageRgb8),
        jpeg_decoder::PixelFormat::L16 | jpeg_decoder::PixelFormat::CMYK32 => None,
    }
    .ok_or_else(|| i18n::t("CannotDecodeImage"))?;
    finish(image, orientation, max_pixels, Some("JPEG".to_string()))
}

fn oriented_target(width: u32, height: u32, orientation: u32, max_pixels: u32) -> (u32, u32) {
    let (w, h) = if matches!(orientation, 5 | 6 | 7 | 8) {
        (height, width)
    } else {
        (width, height)
    };
    fit_within(w, h, max_pixels.max(1)).unwrap_or((w.max(1), h.max(1)))
}

fn is_jpeg(bytes: &[u8]) -> bool {
    bytes.len() >= 3 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF
}

fn jpeg_orientation(path: &Path) -> u32 {
    let Ok(mut file) = File::open(path) else { return 1 };
    let mut bytes = vec![0u8; 128 * 1024];
    let Ok(n) = file.read(&mut bytes) else { return 1 };
    jpeg_orientation_bytes(&bytes[..n])
}

fn jpeg_orientation_bytes(bytes: &[u8]) -> u32 {
    parse_jpeg_orientation(bytes).unwrap_or(1)
}

/// Read the EXIF Orientation tag (0x0112) from a JPEG APP1 segment.
fn parse_jpeg_orientation(bytes: &[u8]) -> Option<u32> {
    if bytes.len() < 4 || bytes[0] != 0xFF || bytes[1] != 0xD8 {
        return None;
    }
    let mut i = 2;
    while i + 4 < bytes.len() {
        if bytes[i] != 0xFF {
            return None;
        }
        let marker = bytes[i + 1];
        if marker == 0xD9 || marker == 0xDA {
            return None;
        }
        let len = u16::from_be_bytes([bytes[i + 2], bytes[i + 3]]) as usize;
        if len < 2 || i + 2 + len > bytes.len() {
            return None;
        }
        if marker == 0xE1 {
            let payload = &bytes[i + 4..i + 2 + len];
            if let Some(value) = exif_orientation(payload) {
                return Some(value);
            }
        }
        i += 2 + len;
    }
    None
}

fn exif_orientation(payload: &[u8]) -> Option<u32> {
    let rest = payload.strip_prefix(b"Exif\0\0")?;
    if rest.len() < 8 {
        return None;
    }
    let le = rest.starts_with(b"II");
    if !le && !rest.starts_with(b"MM") {
        return None;
    }
    let read_u16 = |off: usize| -> Option<u16> {
        let b = rest.get(off..off + 2)?;
        Some(if le { u16::from_le_bytes([b[0], b[1]]) } else { u16::from_be_bytes([b[0], b[1]]) })
    };
    let read_u32 = |off: usize| -> Option<u32> {
        let b = rest.get(off..off + 4)?;
        Some(if le { u32::from_le_bytes([b[0], b[1], b[2], b[3]]) } else { u32::from_be_bytes([b[0], b[1], b[2], b[3]]) })
    };
    if read_u16(2)? != 42 {
        return None;
    }
    let mut ifd = read_u32(4)? as usize;
    for _ in 0..4 {
        let count = read_u16(ifd)? as usize;
        let entries = ifd + 2;
        for n in 0..count {
            let entry = entries + n * 12;
            let tag = read_u16(entry)?;
            if tag == 0x0112 {
                return Some(u32::from(read_u16(entry + 8)?));
            }
        }
        let next = read_u32(entries + count * 12)?;
        if next == 0 {
            break;
        }
        ifd = next as usize;
    }
    None
}

pub fn bgra_to_rgba(bgra: &[u8], width: u32, height: u32, stride: usize) -> RgbaImage {
    let mut out = RgbaImage::new(width, height);
    for y in 0..height as usize {
        for x in 0..width as usize {
            let i = y * stride + x * 4;
            if i + 3 >= bgra.len() {
                continue;
            }
            let b = bgra[i];
            let g = bgra[i + 1];
            let r = bgra[i + 2];
            let a = bgra[i + 3];
            out.put_pixel(x as u32, y as u32, image::Rgba([r, g, b, a]));
        }
    }
    out
}

/// Shell thumbnails often store opaque pixels with alpha = 0.
pub fn normalize_alpha(bgra: &mut [u8]) {
    if bgra.iter().skip(3).step_by(4).any(|a| *a != 0) {
        return;
    }
    for alpha in bgra.iter_mut().skip(3).step_by(4) {
        *alpha = 255;
    }
}
