#![windows_subsystem = "windows"]

fn main() {
    std::panic::set_hook(Box::new(|info| {
        peek::logutil::error("unhandled panic", Some(&info.to_string()));
    }));
    if let Err(err) = peek::run() {
        peek::logutil::error("startup failed", Some(&err));
        peek::win::msg::error(&peek::i18n::t("StartupFailedTitle"), &err);
    }
}
