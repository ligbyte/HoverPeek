use std::fs;
use std::path::Path;

use super::model::{PreviewKind, PreviewRequest, PreviewResult};
use crate::i18n;
use crate::imaging::DecodedImage;

pub struct SvgPreview;

impl SvgPreview {
    pub fn can_handle(path: &str) -> bool {
        Path::new(path)
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("svg"))
    }

    pub fn generate(request: &PreviewRequest) -> PreviewResult {
        match render(request) {
            Ok(result) => result,
            Err(err) => PreviewResult::from_error(&request.path, err, String::new()),
        }
    }
}

fn render(request: &PreviewRequest) -> Result<PreviewResult, String> {
    let bytes = fs::read(&request.path).map_err(|err| err.to_string())?;
    if bytes.is_empty() {
        return Err(i18n::tf("SvgFileEmpty", &[&request.path]));
    }
    let options = usvg::Options::default();
    let tree = usvg::Tree::from_data(&bytes, &options).map_err(|err| {
        format!("{}: {err}", i18n::t("CannotLoadSvg"))
    })?;
    let size = tree.size();
    let bounds_w = size.width();
    let bounds_h = size.height();
    if bounds_w <= 0.0 || bounds_h <= 0.0 {
        return Err(i18n::tf(
            "SvgInvalidSize",
            &[&bounds_w.to_string(), &bounds_h.to_string()],
        ));
    }
    let long_side = bounds_w.max(bounds_h);
    let scale = request.max_image_pixels as f32 / long_side;
    let width = (bounds_w * scale).round().max(1.0) as u32;
    let height = (bounds_h * scale).round().max(1.0) as u32;
    let mut pixmap = tiny_skia::Pixmap::new(width, height).ok_or_else(|| i18n::t("CannotLoadSvg"))?;
    pixmap.fill(tiny_skia::Color::WHITE);
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    let image = DecodedImage {
        width,
        height,
        rgba: std::sync::Arc::from(pixmap.take()),
        source_width: bounds_w.round().max(1.0) as u32,
        source_height: bounds_h.round().max(1.0) as u32,
        format: Some("SVG".to_string()),
    };
    Ok(PreviewResult {
        kind: PreviewKind::Image,
        image_width: image.source_width,
        image_height: image.source_height,
        image_format: Some("SVG".to_string()),
        source_path: Some(request.path.clone()),
        file_size: bytes.len() as u64,
        image: Some(image),
        ..PreviewResult::empty()
    })
}
