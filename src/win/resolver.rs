use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use uiautomation::types::ControlType;
use uiautomation::types::Point;
use uiautomation::{UIAutomation, UIElement};

use crate::logutil;

struct Cache {
    hwnd: isize,
    path: String,
    at: Instant,
}

pub struct ExplorerResolver {
    cache: Mutex<Option<Cache>>,
}

impl ExplorerResolver {
    pub fn new() -> Self {
        Self { cache: Mutex::new(None) }
    }

    pub fn resolve(&self, x: i32, y: i32) -> Option<String> {
        let automation = UIAutomation::new().ok()?;
        let element = automation.element_from_point(Point::new(x, y)).ok()?;
        let file = find_file_element(&automation, &element)?;
        let name = file.get_name().ok()?;
        if name.is_empty() {
            return None;
        }
        let folder = self.folder_for(&automation, &file)?;
        let full = Path::new(&folder).join(&name);
        if full.exists() {
            Some(full.to_string_lossy().to_string())
        } else {
            None
        }
    }

    fn folder_for(&self, automation: &UIAutomation, item: &UIElement) -> Option<String> {
        let walker = automation.get_control_view_walker().ok()?;
        let mut current = Some(item.clone());
        let mut explorer = None;
        while let Some(node) = current {
            let class = node.get_classname().unwrap_or_default();
            if class == "CabinetWClass" || class == "ExploreWClass" {
                explorer = Some(node);
                break;
            }
            current = walker.get_parent(&node).ok();
        }
        let explorer = explorer?;
        let hwnd = explorer.get_native_window_handle().ok()?.into();
        if let Some(cache) = self.cache.lock().ok().and_then(|guard| guard.clone()) {
            if cache.hwnd == hwnd && cache.at.elapsed() < Duration::from_secs(3) {
                return Some(cache.path);
            }
        }
        let path = folder_from_shell(hwnd).or_else(|| folder_from_address_bar(automation, &explorer))?;
        if let Ok(mut cache) = self.cache.lock() {
            *cache = Some(Cache { hwnd, path: path.clone(), at: Instant::now() });
        }
        Some(path)
    }
}

impl Clone for Cache {
    fn clone(&self) -> Self {
        Self { hwnd: self.hwnd, path: self.path.clone(), at: self.at }
    }
}

fn find_file_element(automation: &UIAutomation, element: &UIElement) -> Option<UIElement> {
    if is_explorer_item(automation, element) {
        return Some(element.clone());
    }
    let walker = automation.get_control_view_walker().ok()?;
    let mut current = Some(element.clone());
    for _ in 0..5 {
        current = walker.get_parent(current.as_ref()?).ok();
        if let Some(node) = &current {
            if is_explorer_item(automation, node) {
                return Some(node.clone());
            }
        }
    }
    None
}

fn is_explorer_item(automation: &UIAutomation, element: &UIElement) -> bool {
    let Ok(control) = element.get_control_type() else { return false };
    if !matches!(
        control,
        ControlType::ListItem
            | ControlType::DataItem
            | ControlType::TreeItem
            | ControlType::Text
            | ControlType::Image
            | ControlType::Group
            | ControlType::Custom
    ) {
        return false;
    }
    let Ok(walker) = automation.get_control_view_walker() else { return false };
    let mut current = Some(element.clone());
    for _ in 0..10 {
        let Some(node) = current else { return false };
        let class = node.get_classname().unwrap_or_default();
        if matches!(
            class.as_str(),
            "CabinetWClass" | "ExploreWClass" | "UIItemsView" | "DirectUIHWND" | "ShellView" | "SHELLDLL_DefView"
        ) {
            return true;
        }
        current = walker.get_parent(&node).ok();
    }
    false
}

fn folder_from_shell(hwnd: isize) -> Option<String> {
    unsafe { shell_location(hwnd) }
}

unsafe fn shell_location(hwnd: isize) -> Option<String> {
    use windows::core::Interface;
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
    use windows::Win32::System::Variant::{VARIANT, VT_I4};
    use windows::Win32::UI::Shell::{IShellWindows, IWebBrowser2, ShellWindows};

    let windows: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_ALL).ok()?;
    let count = windows.Count().ok()?;
    for index in 0..count {
        let mut index_variant = VARIANT::default();
        let inner = &mut *index_variant.Anonymous.Anonymous;
        inner.vt = VT_I4;
        inner.Anonymous.lVal = index;
        let item = windows.Item(&index_variant).ok()?;
        let browser: IWebBrowser2 = item.cast().ok()?;
        let browser_hwnd = browser.HWND().ok()?;
        if browser_hwnd.0 != hwnd {
            continue;
        }
        let url = browser.LocationURL().ok()?;
        if let Some(path) = file_url_to_path(&url.to_string()) {
            return Some(path);
        }
    }
    None
}

fn file_url_to_path(url: &str) -> Option<String> {
    let rest = url.strip_prefix("file://")?;
    let decoded = percent_decode(rest);
    if let Some(path) = decoded.strip_prefix('/') {
        if path.len() >= 3 && path.as_bytes().get(1) == Some(&b':') {
            return Some(path.replace('/', "\\"));
        }
    }
    if !decoded.starts_with('/') {
        return Some(format!("\\\\{}", decoded.replace('/', "\\")));
    }
    None
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(value) = u8::from_str_radix(std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or(""), 16) {
                out.push(value);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

fn folder_from_address_bar(automation: &UIAutomation, explorer: &UIElement) -> Option<String> {
    let condition = automation
        .create_property_condition(
            uiautomation::types::UIProperty::AutomationId,
            "1001".into(),
            None,
        )
        .ok()?;
    let bar = explorer
        .find_first(uiautomation::types::TreeScope::Descendants, &condition)
        .ok()?;
    let value = bar.get_pattern::<uiautomation::patterns::UIValuePattern>().ok()?;
    let path = value.get_value().ok()?;
    if path.is_empty() { None } else { Some(path) }
}

pub fn resolve_at(resolver: &ExplorerResolver, x: i32, y: i32) -> Option<String> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| resolver.resolve(x, y))) {
        Ok(path) => path,
        Err(_) => {
            logutil::warn("file resolver panicked and was ignored");
            None
        }
    }
}
