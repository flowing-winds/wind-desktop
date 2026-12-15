//! Minimal file logger, crash recorder and panic hook.
//!
//! Logs live under the LocalAppData storage root (`StoragePaths::logs_dir`),
//! which already honours `WIND_DESKTOP_HOME`. The writer is deliberately small:
//! one append-only text file with size-based rotation, plus crash reports that
//! survive `panic = "abort"` release builds because the hook runs before abort.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use chrono::Local;

use crate::storage;

const LOG_FILE_NAME: &str = "wind-desktop.log";
const CRASH_FILE_NAME: &str = "latest-crash.log";
/// Rotate once the current file would grow past this many bytes.
pub const MAX_LOG_BYTES: u64 = 2 * 1024 * 1024;
/// Number of rotated files kept (`wind-desktop.log.1` … `.5`).
pub const BACKUP_LIMIT: usize = 5;

struct LogConfig {
    dir: PathBuf,
    max_bytes: u64,
    backups: usize,
}

static CONFIG: OnceLock<LogConfig> = OnceLock::new();
static WRITE_LOCK: Mutex<()> = Mutex::new(());

/// Resolves the log directory and starts the panic hook. Safe to call before
/// anything else in `main`, so failures during start-up still reach the log.
pub fn init() {
    let dir = storage::StoragePaths::discover()
        .map(|paths| paths.logs_dir)
        .unwrap_or_else(|_| std::env::temp_dir().join("WindDesktop").join("logs"));
    let _ = CONFIG.set(LogConfig { dir, max_bytes: MAX_LOG_BYTES, backups: BACKUP_LIMIT });
    let _ = fs::create_dir_all(logs_dir());
    install_panic_hook();
    info("app", &format!(
        "logging started version={} pid={} log={}",
        env!("CARGO_PKG_VERSION"),
        std::process::id(),
        logs_dir().join(LOG_FILE_NAME).display()
    ));
}

pub fn logs_dir() -> PathBuf {
    if let Some(config) = CONFIG.get() {
        return config.dir.clone();
    }
    storage::StoragePaths::discover()
        .map(|paths| paths.logs_dir)
        .unwrap_or_else(|_| std::env::temp_dir().join("WindDesktop").join("logs"))
}

pub fn info(scope: &str, message: &str) {
    log("INFO", scope, message);
}

pub fn warn(scope: &str, message: &str) {
    log("WARN", scope, message);
}

pub fn error(scope: &str, message: &str) {
    log("ERROR", scope, message);
}

fn log(level: &str, scope: &str, message: &str) {
    let Some(config) = CONFIG.get() else { return; };
    let Ok(_guard) = WRITE_LOCK.lock() else { return; };
    let line = format_line(level, scope, message);
    let _ = append_to(&config.dir, config.max_bytes, config.backups, &line);
}

/// Used from the panic hook: never block on a lock the panicking thread might
/// already hold, so a panic inside logging cannot deadlock the crash handler.
fn log_from_panic(scope: &str, message: &str) {
    let Some(config) = CONFIG.get() else { return; };
    let Ok(_guard) = WRITE_LOCK.try_lock() else { return; };
    let line = format_line("PANIC", scope, message);
    let _ = append_to(&config.dir, config.max_bytes, config.backups, &line);
}

fn format_line(level: &str, scope: &str, message: &str) -> String {
    let message = message.replace(|character: char| character == '\r' || character == '\n', " | ");
    format!("{} [{level}] {scope}: {message}\n", Local::now().format("%Y-%m-%d %H:%M:%S"))
}

fn numbered(path: &Path, index: usize) -> PathBuf {
    let name = path.file_name().map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| LOG_FILE_NAME.to_string());
    path.with_file_name(format!("{name}.{index}"))
}

fn rotate(path: &Path, backups: usize) {
    if backups == 0 {
        let _ = fs::remove_file(path);
        return;
    }
    let _ = fs::remove_file(numbered(path, backups));
    for index in (1..backups).rev() {
        let from = numbered(path, index);
        if from.is_file() {
            let _ = fs::rename(&from, numbered(path, index + 1));
        }
    }
    let _ = fs::rename(path, numbered(path, 1));
}

fn append_to(dir: &Path, max_bytes: u64, backups: usize, line: &str) -> std::io::Result<()> {
    fs::create_dir_all(dir)?;
    let path = dir.join(LOG_FILE_NAME);
    let size = fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0);
    // Never rotate an empty file, otherwise a single oversized line would loop.
    if size > 0 && size + line.len() as u64 > max_bytes {
        rotate(&path, backups);
    }
    let mut file = OpenOptions::new().create(true).append(true).open(&path)?;
    file.write_all(line.as_bytes())
}

fn crash_report(thread: &str, location: &str, message: &str) -> String {
    format!(
        "{} [PANIC] thread={thread} location={location}\n{message}\n",
        Local::now().format("%Y-%m-%d %H:%M:%S")
    )
}

fn write_crash_to(dir: &Path, report: &str) -> std::io::Result<()> {
    fs::create_dir_all(dir)?;
    fs::write(dir.join(CRASH_FILE_NAME), report)?;
    let name = format!("crash-{}.log", Local::now().format("%Y%m%d-%H%M%S"));
    fs::write(dir.join(name), report)
}

pub fn write_crash(report: &str) {
    let _ = write_crash_to(&logs_dir(), report);
}

fn install_panic_hook() {
    static INSTALLED: OnceLock<()> = OnceLock::new();
    if INSTALLED.set(()).is_err() {
        return;
    }
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let payload = info.payload();
        let message = payload.downcast_ref::<&str>().map(|text| (*text).to_string())
            .or_else(|| payload.downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "未知 panic 内容".to_string());
        let location = info.location()
            .map(|location| format!("{}:{}:{}", location.file(), location.line(), location.column()))
            .unwrap_or_else(|| "未知位置".to_string());
        let thread = std::thread::current().name().unwrap_or("unnamed").to_string();
        let report = crash_report(&thread, &location, &message);
        log_from_panic("panic", &format!("thread={thread} location={location} {message}"));
        write_crash(&report);
        previous(info);
    }));
}

/// Last `limit` lines of the log file in `dir`, used by diagnostics export.
pub fn recent_log_in(dir: &Path, limit: usize) -> String {
    let content = fs::read_to_string(dir.join(LOG_FILE_NAME)).unwrap_or_default();
    tail_lines(&content, limit)
}

fn tail_lines(content: &str, limit: usize) -> String {
    if limit == 0 {
        return String::new();
    }
    let lines: Vec<&str> = content.lines().collect();
    let start = lines.len().saturating_sub(limit);
    lines[start..].join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_test_dir(label: &str) -> PathBuf {
        let nonce = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let path = std::env::temp_dir().join(format!(
            "wind-desktop-log-{label}-{}-{nonce}", std::process::id()
        ));
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn log_lines_carry_level_scope_and_stay_on_one_line() {
        let line = format_line("WARN", "storage", "first\nsecond");
        assert!(line.contains("[WARN] storage: first | second"));
        assert_eq!(line.matches('\n').count(), 1);
    }

    #[test]
    fn log_rotation_keeps_a_bounded_number_of_files_in_order() {
        let dir = unique_test_dir("rotate");
        for index in 0..14 {
            append_to(&dir, 40, 2, &format!("line-{index}\n")).unwrap();
        }
        assert!(dir.join(LOG_FILE_NAME).is_file());
        assert!(dir.join("wind-desktop.log.1").is_file());
        assert!(dir.join("wind-desktop.log.2").is_file());
        assert!(!dir.join("wind-desktop.log.3").exists());
        let current = fs::read_to_string(dir.join(LOG_FILE_NAME)).unwrap();
        let previous = fs::read_to_string(dir.join("wind-desktop.log.1")).unwrap();
        let oldest = fs::read_to_string(dir.join("wind-desktop.log.2")).unwrap();
        assert!(current.contains("line-13"));
        assert!(!current.contains("line-9"));
        assert!(previous.contains("line-9"));
        assert!(!previous.contains("line-4"));
        assert!(oldest.contains("line-4"));
        // A single line larger than the limit still lands in a fresh file.
        append_to(&dir, 8, 2, "oversized-line\n").unwrap();
        let current = fs::read_to_string(dir.join(LOG_FILE_NAME)).unwrap();
        assert!(current.contains("oversized-line"));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn crash_reports_write_latest_and_timestamped_copies() {
        let dir = unique_test_dir("crash");
        let report = crash_report("main", "src/ui.rs:10:5", "boom");
        write_crash_to(&dir, &report).unwrap();
        assert_eq!(fs::read_to_string(dir.join(CRASH_FILE_NAME)).unwrap(), report);
        assert!(report.contains("[PANIC] thread=main location=src/ui.rs:10:5"));
        assert!(report.contains("boom"));
        let crash_files: Vec<_> = fs::read_dir(&dir).unwrap()
            .filter_map(|entry| entry.ok())
            .filter(|entry| entry.file_name().to_string_lossy().starts_with("crash-"))
            .collect();
        assert_eq!(crash_files.len(), 1);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn recent_log_tail_keeps_only_the_requested_lines() {
        assert_eq!(tail_lines("a\nb\nc\n", 2), "b\nc");
        assert_eq!(tail_lines("a\nb", 10), "a\nb");
        assert_eq!(tail_lines("a\nb", 0), "");
    }
}
