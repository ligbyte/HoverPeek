pub fn fit_within(width: u32, height: u32, max_dimension: u32) -> Option<(u32, u32)> {
    if width == 0 || height == 0 || max_dimension == 0 {
        return None;
    }
    if width <= max_dimension && height <= max_dimension {
        return Some((width, height));
    }
    let scale = (max_dimension as f64 / width as f64).min(max_dimension as f64 / height as f64);
    Some((
        ((width as f64) * scale).round().max(1.0) as u32,
        ((height as f64) * scale).round().max(1.0) as u32,
    ))
}

pub fn to_physical_pixels(logical_pixels: u32, mut dpi_scale: f64) -> u32 {
    if dpi_scale <= 0.0 || dpi_scale.is_nan() {
        dpi_scale = 1.0;
    }
    ((logical_pixels as f64) * dpi_scale).round().max(1.0) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_images_are_not_upscaled() {
        assert_eq!(fit_within(40, 20, 800), Some((40, 20)));
    }

    #[test]
    fn large_images_keep_aspect() {
        assert_eq!(fit_within(2000, 1000, 800), Some((800, 400)));
    }

    #[test]
    fn extreme_aspect_is_at_least_one_pixel() {
        assert_eq!(fit_within(20000, 3, 800), Some((800, 1)));
    }

    #[test]
    fn dpi_scales_the_decode_budget() {
        assert_eq!(to_physical_pixels(800, 1.5), 1200);
        assert_eq!(to_physical_pixels(800, 0.0), 800);
    }
}
