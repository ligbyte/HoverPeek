use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::sync::Arc;

use super::model::{
    PreviewKind, PreviewRequest, PreviewResult, ThumbnailSource, has_ext, image_extensions_raster,
};
use crate::i18n;
use crate::imaging::{self, DecodedImage};

pub struct ImagePreview;

impl ImagePreview {
    pub fn can_handle(path: &str) -> bool {
        has_ext(path, image_extensions_raster())
    }

    pub fn generate(request: &PreviewRequest, shell: Option<&dyn ThumbnailSource>) -> PreviewResult {
        let path = Path::new(&request.path);
        let file_size = match std::fs::metadata(path) {
            Ok(meta) => meta.len(),
            Err(err) => {
                return PreviewResult::from_error(&request.path, err.to_string(), err.to_string());
            }
        };
        if file_size == 0 {
            return PreviewResult::from_error(
                &request.path,
                i18n::tf("FileEmpty", &[&request.path]),
                String::new(),
            );
        }
        match decode_file(request, file_size) {
            Ok(Some(result)) => result,
            Ok(None) => shell
                .and_then(|shell| shell.get(&request.path, request.max_image_pixels, false))
                .map(|image| to_result(image, ext_format(&request.path), &request.path, file_size))
                .unwrap_or_else(|| {
                    PreviewResult::from_error(
                        &request.path,
                        i18n::tf("CannotDecodeImage", &[&request.path, &file_size.to_string()]),
                        String::new(),
                    )
                }),
            Err(err) => PreviewResult::from_error(&request.path, err, String::new()),
        }
    }

    pub fn from_bytes(bytes: &[u8], request: &PreviewRequest) -> PreviewResult {
        if bytes.is_empty() {
            return PreviewResult::from_error(
                &request.path,
                i18n::tf("FileEmpty", &[&request.path]),
                String::new(),
            );
        }
        if request.animate_gif && imaging::is_gif(bytes) {
            return gif_result(bytes, request, bytes.len() as u64);
        }
        match imaging::decode_bytes(bytes, request.max_image_pixels, None) {
            Ok(image) => {
                let format = image.format.clone().unwrap_or_else(|| "?".to_string());
                to_result(image, format, &request.path, bytes.len() as u64)
            }
            Err(err) => PreviewResult::from_error(&request.path, err, String::new()),
        }
    }
}

fn decode_file(request: &PreviewRequest, file_size: u64) -> Result<Option<PreviewResult>, String> {
    let mut file = File::open(&request.path).map_err(|err| err.to_string())?;
    let mut header = [0u8; 6];
    let n = file.read(&mut header).map_err(|err| err.to_string())?;
    if request.animate_gif && imaging::is_gif(&header[..n]) {
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes).map_err(|err| err.to_string())?;
        let mut all = header[..n].to_vec();
        all.append(&mut bytes);
        return Ok(Some(gif_result(&all, request, file_size)));
    }
    match imaging::decode_path(Path::new(&request.path), request.max_image_pixels) {
        Ok(image) => {
            let format = image.format.clone().unwrap_or_else(|| ext_format(&request.path));
            Ok(Some(to_result(image, format, &request.path, file_size)))
        }
        Err(err) => {
            let lower = err.to_ascii_lowercase();
            if lower.contains("format") || lower.contains("unsupported") || lower.contains("decoder") {
                Ok(None)
            } else {
                Err(err)
            }
        }
    }
}

fn gif_result(bytes: &[u8], request: &PreviewRequest, file_size: u64) -> PreviewResult {
    let first = imaging::decode_bytes(bytes, request.max_image_pixels, Some("GIF")).ok();
    PreviewResult {
        kind: PreviewKind::Image,
        image: first.clone(),
        gif_bytes: Some(Arc::from(bytes)),
        image_width: first.as_ref().map(|i| i.source_width).unwrap_or(0),
        image_height: first.as_ref().map(|i| i.source_height).unwrap_or(0),
        image_format: Some("GIF".to_string()),
        source_path: Some(request.path.clone()),
        file_size,
        ..PreviewResult::empty()
    }
}

fn to_result(image: DecodedImage, format: String, path: &str, file_size: u64) -> PreviewResult {
    PreviewResult {
        kind: PreviewKind::Image,
        image_width: if image.source_width > 0 { image.source_width } else { image.width },
        image_height: if image.source_height > 0 { image.source_height } else { image.height },
        image_format: Some(format),
        source_path: Some(path.to_string()),
        file_size,
        image: Some(image),
        ..PreviewResult::empty()
    }
}

fn ext_format(path: &str) -> String {
    Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("?")
        .to_ascii_uppercase()
}
