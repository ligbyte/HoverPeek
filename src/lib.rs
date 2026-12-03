#![allow(unsafe_op_in_unsafe_fn)]

pub mod hover;
pub mod i18n;
pub mod imaging;
pub mod logutil;
pub mod placement;
pub mod preview;
pub mod settings;
pub mod textutil;
pub mod ui;
pub mod win;

pub fn run() -> Result<(), String> {
    win::dpi::enable_per_monitor_v2();
    let mut service = settings::SettingsService::open();
    let current = service.current();
    i18n::init(&current.language);
    if current.start_with_windows {
        win::startup::set_run_at_startup(true);
    }
    logutil::info(&format!("Peek started, settings: {}", service.path().display()));
    let result = ui::run(&mut service);
    logutil::info("Peek stopped");
    result
}
