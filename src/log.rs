//! Tiny local-only diagnostic log: `<exe_dir>\data\chatjimmy.log`.
//!
//! One line per event: `YYYY-MM-DD HH:MM:SS.mmm [LEVEL] message`, appended
//! and flushed per write so the file survives a crash/hang — the whole point
//! is that the user can hand this file over when something misbehaves.
//!
//! The logger has its OWN leaf-level mutex: it never calls back into app
//! code and is safe to call from any thread (UI, worker) at any time.
//! No message *content* is ever logged — lengths and metadata only.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
#[cfg(not(windows))]
use std::time::{SystemTime, UNIX_EPOCH};

/// Rotate at startup once the log grows past this size.
pub const MAX_LOG_BYTES: u64 = 512 * 1024;

static LOG_FILE: OnceLock<Mutex<File>> = OnceLock::new();
static LOG_PATH: OnceLock<PathBuf> = OnceLock::new();

pub fn log_path(dir: &Path) -> PathBuf {
    dir.join("chatjimmy.log")
}

pub fn should_rotate(size_bytes: u64) -> bool {
    size_bytes > MAX_LOG_BYTES
}

pub fn format_line(timestamp: &str, level: &str, message: &str) -> String {
    format!("{timestamp} [{level}] {message}")
}

/// (year, month, day) for a count of days since 1970-01-01
/// (Howard Hinnant's civil-from-days algorithm).
#[allow(dead_code)] // used by the non-Windows UTC timestamp path + tests
pub fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097; // [0, 146096]
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365; // [0, 399]
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
    let mp = (5 * doy + 2) / 153; // [0, 11]
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32; // [1, 31]
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32; // [1, 12]
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg(windows)]
fn timestamp_now() -> String {
    use windows_sys::Win32::Foundation::SYSTEMTIME;
    use windows_sys::Win32::System::SystemInformation::GetLocalTime;
    let mut st: SYSTEMTIME = unsafe { std::mem::zeroed() };
    unsafe { GetLocalTime(&mut st) };
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}",
        st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond, st.wMilliseconds
    )
}

#[cfg(not(windows))]
fn timestamp_now() -> String {
    // No local-timezone source in std on this path; use UTC.
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let secs = now.as_secs() as i64;
    let days = secs.div_euclid(86_400);
    let tod = secs.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02}.{:03}",
        tod / 3600,
        (tod % 3600) / 60,
        tod % 60,
        now.subsec_millis()
    )
}

/// Open (creating if needed) the log file in `dir`, rotating first if the
/// existing file exceeds [`MAX_LOG_BYTES`]. Idempotent.
pub fn init(dir: &Path) {
    if LOG_FILE.get().is_some() {
        return;
    }
    let _ = fs::create_dir_all(dir);
    let path = log_path(dir);
    if let Ok(meta) = fs::metadata(&path) {
        if should_rotate(meta.len()) {
            let old = path.with_extension("log.old");
            let _ = fs::remove_file(&old);
            let _ = fs::rename(&path, &old);
        }
    }
    if let Ok(file) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = LOG_PATH.set(path);
        let _ = LOG_FILE.set(Mutex::new(file));
    }
}

/// The active log path, if logging was initialised.
#[allow(dead_code)] // kept for diagnostics callers
pub fn active_path() -> Option<PathBuf> {
    LOG_PATH.get().cloned()
}

pub fn write(level: &str, message: &str) {
    if LOG_FILE.get().is_none() {
        init(&crate::config::data_dir());
    }
    if let Some(lock) = LOG_FILE.get() {
        if let Ok(mut file) = lock.lock() {
            let line = format_line(&timestamp_now(), level, message);
            let _ = writeln!(file, "{line}");
            let _ = file.flush();
        }
    }
}

pub fn info(message: &str) {
    write("INFO", message);
}

#[allow(dead_code)] // used by the Windows GUI path
pub fn warn(message: &str) {
    write("WARN", message);
}

pub fn error(message: &str) {
    write("ERROR", message);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_format_is_timestamp_level_message() {
        assert_eq!(
            format_line("2026-12-01 18:30:00.123", "INFO", "hello"),
            "2026-12-01 18:30:00.123 [INFO] hello"
        );
    }

    #[test]
    fn rotation_threshold() {
        assert!(!should_rotate(0));
        assert!(!should_rotate(MAX_LOG_BYTES));
        assert!(should_rotate(MAX_LOG_BYTES + 1));
    }

    #[test]
    fn civil_dates() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(10_957), (2000, 1, 1));
        assert_eq!(civil_from_days(19_723), (2024, 1, 1));
        assert_eq!(civil_from_days(19_782), (2024, 2, 29));
    }
}
