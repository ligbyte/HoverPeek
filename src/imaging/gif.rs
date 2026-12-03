use std::io::Cursor;
use std::sync::Arc;

use image::RgbaImage;

use super::math::fit_within;
use super::raster::DecodedImage;

#[derive(Clone, Debug)]
pub struct GifFrame {
    pub image: DecodedImage,
    pub delay_ms: u32,
}

pub fn decode_gif(bytes: &[u8], max_pixels: u32) -> Result<Vec<GifFrame>, String> {
    let mut options = gif::DecodeOptions::new();
    options.set_color_output(gif::ColorOutput::Indexed);
    let mut decoder = options.read_info(Cursor::new(bytes)).map_err(|err| err.to_string())?;
    let width = decoder.width() as usize;
    let height = decoder.height() as usize;
    if width == 0 || height == 0 || width.saturating_mul(height) > 8_000_000 {
        return Err("gif too large to animate".into());
    }
    let global = decoder.global_palette().map(|p| p.to_vec());
    let mut canvas = vec![0u8; width * height * 4];
    let mut previous: Option<Vec<u8>> = None;
    let mut frames = Vec::new();
    let (target_w, target_h) = fit_within(width as u32, height as u32, max_pixels.max(1))
        .unwrap_or((width as u32, height as u32));

    loop {
        let frame = match decoder.read_next_frame().map_err(|err| err.to_string())? {
            Some(frame) => frame.clone(),
            None => break,
        };
        if matches!(frame.dispose, gif::DisposalMethod::Previous) {
            previous = Some(canvas.clone());
        }
        blit(&mut canvas, width, &frame, global.as_deref());
        let rgba = if target_w == width as u32 && target_h == height as u32 {
            RgbaImage::from_raw(width as u32, height as u32, canvas.clone()).unwrap()
        } else {
            let full = RgbaImage::from_raw(width as u32, height as u32, canvas.clone()).unwrap();
            image::imageops::resize(&full, target_w, target_h, image::imageops::FilterType::Triangle)
        };
        let delay_cs = frame.delay;
        let delay_ms = if delay_cs == 0 { 100 } else { u32::from(delay_cs) * 10 };
        frames.push(GifFrame {
            image: DecodedImage::from_rgba(rgba, width as u32, height as u32, Some("GIF".to_string())),
            delay_ms,
        });
        match frame.dispose {
            gif::DisposalMethod::Background => clear_rect(&mut canvas, width, &frame),
            gif::DisposalMethod::Previous => {
                if let Some(prev) = previous.take() {
                    canvas = prev;
                }
            }
            _ => {}
        }
        if frames.len() >= 300 {
            break;
        }
    }
    if frames.is_empty() {
        return Err("gif has no frames".into());
    }
    let _ = Arc::new(());
    Ok(frames)
}

fn blit(canvas: &mut [u8], canvas_w: usize, frame: &gif::Frame<'_>, global: Option<&[u8]>) {
    let palette = frame.palette.as_deref().or(global);
    let Some(palette) = palette else { return };
    let transparent = frame.transparent;
    let fw = frame.width as usize;
    let left = frame.left as usize;
    let top = frame.top as usize;
    for y in 0..frame.height as usize {
        for x in 0..fw {
            let idx = frame.buffer[y * fw + x];
            if Some(idx) == transparent {
                continue;
            }
            let p = idx as usize * 3;
            if p + 2 >= palette.len() {
                continue;
            }
            let dx = left + x;
            let dy = top + y;
            if dx >= canvas_w || dy >= canvas.len() / (canvas_w * 4) {
                continue;
            }
            let o = (dy * canvas_w + dx) * 4;
            canvas[o] = palette[p];
            canvas[o + 1] = palette[p + 1];
            canvas[o + 2] = palette[p + 2];
            canvas[o + 3] = 255;
        }
    }
}

fn clear_rect(canvas: &mut [u8], canvas_w: usize, frame: &gif::Frame<'_>) {
    let left = frame.left as usize;
    let top = frame.top as usize;
    for y in 0..frame.height as usize {
        for x in 0..frame.width as usize {
            let dx = left + x;
            let dy = top + y;
            if dx >= canvas_w {
                continue;
            }
            let o = (dy * canvas_w + dx) * 4;
            if o + 3 < canvas.len() {
                canvas[o] = 0;
                canvas[o + 1] = 0;
                canvas[o + 2] = 0;
                canvas[o + 3] = 0;
            }
        }
    }
}
