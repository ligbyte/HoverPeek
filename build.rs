fn main() {
    let manifest = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let icon = std::path::Path::new(r"F:\app_icon.ico");
    let bundled = manifest.join("assets").join("app_icon.ico");
    println!("cargo:rerun-if-changed=F:/app_icon.ico");
    if icon.exists() {
        if let Some(parent) = bundled.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Err(err) = std::fs::copy(icon, &bundled) {
            println!("cargo:warning=could not copy app icon: {err}");
        }
    }
    let source = if icon.exists() { icon.to_path_buf() } else { bundled };
    if !source.exists() {
        println!("cargo:warning=F:\\\\app_icon.ico was not found; the executable keeps the default icon");
        return;
    }
    let mut res = winresource::WindowsResource::new();
    res.set_icon(source.to_str().unwrap_or(r"F:\app_icon.ico"));
    if let Err(err) = res.compile() {
        println!("cargo:warning=could not embed app icon: {err}");
    }
}
