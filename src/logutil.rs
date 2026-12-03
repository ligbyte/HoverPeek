use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;
use std::thread::ThreadId;

use chrono::Local;

const MAX_BYTES: u64 = 1024 * 1024;

static LOCK: Mutex<()> = Mutex::new(());

pub fn log_directory() -> PathBuf {
    if let Ok(over) = std::env::var("PEEK_LOG_DIR") {
        if !over.is_empty() {
            return PathBuf::from(over);
        }
    }
    app_data_dir().join("logs")
}

pub fn log_file() -> PathBuf {
    log_directory().join("peek.log")
}

pub fn app_data_dir() -> PathBuf {
    if let Ok(over) = std::env::var("PEEK_DATA_DIR") {
        if !over.is_empty() {
            return PathBuf::from(over);
        }
    }
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("Peek")
}

pub fn info(message: &str) {
    write("INFO", message, None);
}

pub fn warn(message: &str) {
    write("WARN", message, None);
}

pub fn error(message: &str, detail: Option<&str>) {
    write("ERROR", message, detail);
}

fn write(level: &str, message: &str, detail: Option<&str>) {
    let now = Local::now().format("%Y-%m-%d %H:%M:%S%.3f");
    let thread = format_thread(std::thread::current().id());
    let mut line = format!("{now} [{level}] [{thread}] {message}");
    if let Some(detail) = detail {
        line.push('\n');
        line.push_str(detail);
    }
    line.push('\n');
    if let Err(err) = write_file(&line) {
        eprintln!("{line}(log write failed: {err})");
    }
}

fn write_file(line: &str) -> std::io::Result<()> {
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = log_directory();
    fs::create_dir_all(&dir)?;
    let path = log_file();
    if let Ok(meta) = fs::metadata(&path) {
        if meta.len() > MAX_BYTES {
            let rotated = path.with_extension("log.1");
            let _ = fs::remove_file(&rotated);
            let _ = fs::rename(&path, rotated);
        }
    }
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    file.write_all(line.as_bytes())?;
    Ok(())
}

fn format_thread(id: ThreadId) -> String {
    format!("{id:?}")
}
