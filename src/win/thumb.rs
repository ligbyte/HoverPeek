use std::mem::size_of;
use std::sync::Arc;

use windows::core::PCWSTR;
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{
    DeleteObject, GetDC, GetDIBits, GetObjectW, ReleaseDC, BITMAP, BITMAPINFO, BITMAPINFOHEADER,
    DIB_RGB_COLORS, HBITMAP, HDC,
};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::Shell::{
    SHCreateItemFromParsingName, IShellItemImageFactory, SIIGBF_INCACHEONLY, SIIGBF_RESIZETOFIT,
    SIIGBF_THUMBNAILONLY,
};

use crate::imaging::{self, DecodedImage};
use crate::preview::ThumbnailSource;

pub struct ShellThumbnails;

impl ShellThumbnails {
    pub fn new() -> Arc<Self> {
        Arc::new(Self)
    }
}

impl ThumbnailSource for ShellThumbnails {
    fn get(&self, path: &str, max_pixels: u32, cache_only: bool) -> Option<DecodedImage> {
        let path = path.to_string();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let result = unsafe { read_thumbnail(&path, max_pixels, cache_only) };
            let _ = tx.send(result);
        });
        rx.recv().ok().flatten()
    }
}

unsafe fn read_thumbnail(path: &str, max_pixels: u32, cache_only: bool) -> Option<DecodedImage> {
    let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
    let item: IShellItemImageFactory = SHCreateItemFromParsingName(PCWSTR(wide.as_ptr()), None).ok()?;
    let mut flags = SIIGBF_RESIZETOFIT | SIIGBF_THUMBNAILONLY;
    if cache_only {
        flags |= SIIGBF_INCACHEONLY;
    }
    let bitmap = item
        .GetImage(
            SIZE { cx: max_pixels as i32, cy: max_pixels as i32 },
            flags,
        )
        .ok()?;
    let image = bitmap_to_image(bitmap);
    let _ = DeleteObject(bitmap.into());
    CoUninitialize();
    image
}

unsafe fn bitmap_to_image(bitmap: HBITMAP) -> Option<DecodedImage> {
    let mut info = BITMAP::default();
    if GetObjectW(bitmap.into(), size_of::<BITMAP>() as i32, Some(&mut info as *mut _ as *mut _)) == 0 {
        return None;
    }
    let width = info.bmWidth;
    let height = info.bmHeight.unsigned_abs();
    if width <= 0 || height == 0 {
        return None;
    }
    let header = BITMAPINFOHEADER {
        biSize: size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: width,
        biHeight: -(height as i32),
        biPlanes: 1,
        biBitCount: 32,
        biCompression: 0,
        ..Default::default()
    };
    let mut pixels = vec![0u8; (width as usize) * (height as usize) * 4];
    let hdc = GetDC(None);
    let mut info = BITMAPINFO { bmiHeader: header, ..Default::default() };
    let read = GetDIBits(
        hdc,
        bitmap,
        0,
        height,
        Some(pixels.as_mut_ptr() as *mut _),
        &mut info,
        DIB_RGB_COLORS,
    );
    ReleaseDC(None, hdc);
    if read == 0 {
        return None;
    }
    imaging::normalize_alpha(&mut pixels);
    let rgba = imaging::bgra_to_rgba(&pixels, width as u32, height, (width as usize) * 4);
    Some(DecodedImage::from_rgba(rgba, width as u32, height, None))
}

#[allow(dead_code)]
fn _hdc(hdc: HDC) -> HDC {
    hdc
}
