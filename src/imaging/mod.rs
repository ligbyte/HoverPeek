mod gif;
mod math;
mod raster;

pub use gif::{GifFrame, decode_gif};
pub use math::{fit_within, to_physical_pixels};
pub use raster::{DecodedImage, apply_orientation, bgra_to_rgba, decode_bytes, decode_path, is_gif, normalize_alpha};
