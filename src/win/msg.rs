use std::os::windows::ffi::OsStrExt;

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    MessageBoxW, MB_ICONERROR, MB_ICONINFORMATION, MB_ICONQUESTION, MB_OK, MB_YESNO, IDYES,
};
use windows::core::PCWSTR;

pub fn error(title: &str, message: &str) {
    dialog(title, message, MB_OK | MB_ICONERROR);
}

pub fn info(title: &str, message: &str) {
    dialog(title, message, MB_OK | MB_ICONINFORMATION);
}

pub fn confirm(title: &str, message: &str) -> bool {
    dialog(title, message, MB_YESNO | MB_ICONQUESTION) == IDYES.0
}

fn dialog(title: &str, message: &str, flags: windows::Win32::UI::WindowsAndMessaging::MESSAGEBOX_STYLE) -> i32 {
    let title = wide(title);
    let message = wide(message);
    unsafe { MessageBoxW(Some(HWND::default()), PCWSTR(message.as_ptr()), PCWSTR(title.as_ptr()), flags).0 }
}

fn wide(text: &str) -> Vec<u16> {
    std::ffi::OsStr::new(text).encode_wide().chain(std::iter::once(0)).collect()
}
