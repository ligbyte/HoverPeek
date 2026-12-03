use std::os::windows::ffi::OsStrExt;

use windows::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE,
    REG_SZ, REG_VALUE_TYPE,
};
use windows::core::{w, PCWSTR};

const RUN_VALUE: &str = "Peek";

pub fn set_run_at_startup(enable: bool) {
    let exe = std::env::current_exe().unwrap_or_default();
    let quoted = format!("\"{}\"", exe.display());
    unsafe {
        let mut key = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run"),
            Some(0),
            KEY_SET_VALUE,
            &mut key,
        )
        .is_err()
        {
            crate::logutil::warn("failed to open the Windows startup registry key");
            return;
        }
        let name = wide(RUN_VALUE);
        let result = if enable {
            let data = wide(&quoted);
            let bytes = std::slice::from_raw_parts(data.as_ptr() as *const u8, data.len() * 2);
            RegSetValueExW(key, PCWSTR(name.as_ptr()), Some(0), REG_SZ, Some(bytes))
        } else {
            RegDeleteValueW(key, PCWSTR(name.as_ptr()))
        };
        if result.0 != 0 && (enable || result.0 != 2) {
            crate::logutil::warn(&format!("failed to update startup registration: {}", result.0));
        }
        let _ = RegCloseKey(key);
    }
}

fn wide(text: &str) -> Vec<u16> {
    std::ffi::OsStr::new(text).encode_wide().chain(std::iter::once(0)).collect()
}

#[allow(dead_code)]
fn _type(value: REG_VALUE_TYPE) -> REG_VALUE_TYPE {
    value
}
