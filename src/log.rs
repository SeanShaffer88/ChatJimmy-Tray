//! Tiny local-only session log: `<exe_dir>\data\run.log`.
//!
//! One line per event: `YYYY-MM-DD HH:MM:SS.mmm [LEVEL] message`, appended
//! and flushed per write so the file survives a crash/hang — the whole point
//! is that the user can hand this file over when something misbehaves.
//! (Pre-v0.1.3 builds wrote `chatjimmy.log`; an old file is left untouched.)
//!
//! The logger has its OWN leaf-level mutex: it never calls back into app
//! code and is safe to call from any thread (UI, worker) at any time.
//! No message *content* is ever logged — lengths and metadata only — and
//! every line passes through [`redact`] in the write path, so secrets
//! (API keys, passwords, tokens, ...) cannot reach the file even if a
//! caller formats one into a message by mistake.
//!
//! Fatal-error tracking also lives here: [`mark_fatal`] records that the
//! run failed, and the GUI's exit handling (panic hook, unhandled-exception
//! filter, end of `main`) calls [`open_log_in_editor`] so `run.log` opens
//! in the user's default text editor after an error or crash — never on a
//! clean exit, and never from the headless/CLI paths.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
#[cfg(not(windows))]
use std::time::{SystemTime, UNIX_EPOCH};

/// Rotate at startup once the log grows past this size.
pub const MAX_LOG_BYTES: u64 = 512 * 1024;

static LOG_FILE: OnceLock<Mutex<File>> = OnceLock::new();
static LOG_PATH: OnceLock<PathBuf> = OnceLock::new();

/// Set when the run has failed (panic, unhandled exception, or a fatal
/// startup/component error). The GUI exit path opens `run.log` when set.
#[allow(dead_code)] // read by the Windows GUI exit path
static FATAL: AtomicBool = AtomicBool::new(false);
/// The log may be auto-opened at most once per process.
#[allow(dead_code)] // used by the Windows GUI exit path
static OPENED_ONCE: AtomicBool = AtomicBool::new(false);

pub fn log_path(dir: &Path) -> PathBuf {
    dir.join("run.log")
}

/// Record a fatal error: logs an ERROR line and flags the run as failed
/// so the GUI exit handler auto-opens `run.log`.
#[allow(dead_code)] // called from the Windows GUI path
pub fn mark_fatal(reason: &str) {
    FATAL.store(true, Ordering::SeqCst);
    error(&format!("fatal: {reason}"));
}

#[allow(dead_code)] // read by the Windows GUI exit path
pub fn is_fatal() -> bool {
    FATAL.load(Ordering::SeqCst)
}

/// Open a file with the OS default application via
/// `ShellExecuteW("open", ...)`. THE shared helper for this (v0.2.0:
/// the tray menu's Open Log / Open Config commands used to duplicate
/// the call in the window code). Returns true when ShellExecuteW
/// reports success (> 32). Callers must not hold the app state lock
/// (ShellExecuteW can dispatch messages).
#[cfg(windows)]
pub fn open_with_default_app(path: &Path) -> bool {
    let file_w: Vec<u16> = path
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let op_w: Vec<u16> = "open\0".encode_utf16().collect();
    let rc = unsafe {
        windows_sys::Win32::UI::Shell::ShellExecuteW(
            std::ptr::null_mut(),
            op_w.as_ptr(),
            file_w.as_ptr(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            1, // SW_SHOWNORMAL
        )
    };
    (rc as usize) > 32
}

#[cfg(not(windows))]
#[allow(dead_code)] // the Windows GUI path is the real caller
pub fn open_with_default_app(_path: &Path) -> bool {
    false
}

/// Open `run.log` in the user's default text editor (the `.log` file
/// association). Fires at most once per process. Windows GUI only; a
/// no-op elsewhere. Callers must not hold the app state lock
/// (ShellExecuteW can dispatch messages).
#[cfg(windows)]
pub fn open_log_in_editor() {
    if OPENED_ONCE.swap(true, Ordering::SeqCst) {
        return;
    }
    let path = match active_path() {
        Some(p) => p,
        None => log_path(&crate::config::data_dir()),
    };
    info(&format!(
        "auto-opening run.log in default editor (fatal error): {}",
        path.display()
    ));
    open_with_default_app(&path);
}

#[cfg(not(windows))]
#[allow(dead_code)] // the Windows GUI path is the real caller
pub fn open_log_in_editor() {}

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

/// Key names (matched case-insensitively) whose values are secrets.
const SENSITIVE_KEYS: &[&str] = &[
    "authorization",
    "password",
    "api_key",
    "api-key",
    "apikey",
    "passwd",
    "secret",
    "bearer",
    "cookie",
    "session",
    "token",
    "auth",
    "pwd",
];

fn is_key_boundary(bytes: &[u8], i: usize) -> bool {
    i == 0
        || !(bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_' || bytes[i - 1] == b'-')
}

fn match_key_at(bytes: &[u8], i: usize) -> Option<usize> {
    // Longest keys first so e.g. `authorization` wins over `auth`.
    for key in SENSITIVE_KEYS {
        let kb = key.as_bytes();
        if bytes.len() - i >= kb.len()
            && bytes[i..i + kb.len()]
                .iter()
                .zip(kb.iter())
                .all(|(a, b)| a.eq_ignore_ascii_case(b))
        {
            return Some(kb.len());
        }
    }
    None
}

fn is_value_delim(b: u8) -> bool {
    b.is_ascii_whitespace() || matches!(b, b',' | b';' | b'&' | b'#')
}

/// Redact secrets from a log line. Hand-rolled (no regex dependency):
/// `key=value` / `key: value` pairs whose key is sensitive, URL query
/// parameters with sensitive names (same `key=value` shape after `?`/`&`),
/// and `Bearer <token>` / `Basic <token>` credentials anywhere in the
/// line have their values replaced with `***`. Everything else is left
/// byte-for-byte unchanged.
pub fn redact(line: &str) -> String {
    let bytes = line.as_bytes();
    let mut out = String::with_capacity(line.len());
    let mut i = 0usize;
    let mut copied = 0usize; // bytes[..copied] already flushed to out
    while i < bytes.len() {
        // Scheme credentials: `Bearer <token>` / `Basic <token>`.
        let scheme_len = if is_key_boundary(bytes, i) {
            ["bearer", "basic"]
                .iter()
                .find(|s| {
                    let sb = s.as_bytes();
                    bytes.len() - i > sb.len()
                        && bytes[i..i + sb.len()]
                            .iter()
                            .zip(sb.iter())
                            .all(|(a, b)| a.eq_ignore_ascii_case(b))
                        && bytes[i + sb.len()] == b' '
                })
                .map(|s| s.len())
        } else {
            None
        };
        if let Some(slen) = scheme_len {
            let val_start = i + slen + 1;
            let mut val_end = val_start;
            while val_end < bytes.len()
                && !is_value_delim(bytes[val_end])
                && bytes[val_end] != b'"'
                && bytes[val_end] != b'\''
            {
                val_end += 1;
            }
            if val_end > val_start {
                out.push_str(&line[copied..val_start]);
                out.push_str("***");
                copied = val_end;
                i = val_end;
                continue;
            }
        }
        // Key-value: sensitive key, optional spaces, `=` or `:`, optional
        // spaces, optional opening quote, then the value.
        if is_key_boundary(bytes, i) {
            if let Some(klen) = match_key_at(bytes, i) {
                let mut j = i + klen;
                while j < bytes.len() && bytes[j] == b' ' {
                    j += 1;
                }
                if j < bytes.len() && (bytes[j] == b'=' || bytes[j] == b':') {
                    j += 1;
                    while j < bytes.len() && bytes[j] == b' ' {
                        j += 1;
                    }
                    let quote = if j < bytes.len() && (bytes[j] == b'"' || bytes[j] == b'\'') {
                        let q = bytes[j];
                        j += 1;
                        Some(q)
                    } else {
                        None
                    };
                    let val_start = j;
                    let mut val_end = val_start;
                    if let Some(q) = quote {
                        while val_end < bytes.len() {
                            if bytes[val_end] == q {
                                // A quote preceded by an ODD run of
                                // backslashes is escaped (\" inside a
                                // JSON string), not the terminator —
                                // keep scanning, or the tail of the
                                // secret leaks past the redaction.
                                let mut backslashes = 0usize;
                                let mut k = val_end;
                                while k > val_start && bytes[k - 1] == b'\\' {
                                    backslashes += 1;
                                    k -= 1;
                                }
                                if backslashes.is_multiple_of(2) {
                                    break;
                                }
                            }
                            val_end += 1;
                        }
                    } else {
                        while val_end < bytes.len()
                            && !is_value_delim(bytes[val_end])
                            && bytes[val_end] != b'"'
                            && bytes[val_end] != b'\''
                        {
                            val_end += 1;
                        }
                        // `Authorization: Bearer <token>` / `Basic <token>`:
                        // the value is just the scheme word — extend the
                        // redaction over the credential that follows it so
                        // the token itself cannot leak.
                        let word = &line[val_start..val_end];
                        if word.eq_ignore_ascii_case("bearer") || word.eq_ignore_ascii_case("basic")
                        {
                            let mut k = val_end;
                            while k < bytes.len() && bytes[k] == b' ' {
                                k += 1;
                            }
                            if k > val_end && k < bytes.len() && !is_value_delim(bytes[k]) {
                                val_end = k;
                                while val_end < bytes.len()
                                    && !is_value_delim(bytes[val_end])
                                    && bytes[val_end] != b'"'
                                    && bytes[val_end] != b'\''
                                {
                                    val_end += 1;
                                }
                            }
                        }
                    }
                    if val_end > val_start {
                        out.push_str(&line[copied..val_start]);
                        out.push_str("***");
                        copied = val_end;
                        i = val_end;
                        continue;
                    }
                }
            }
        }
        i += 1;
    }
    out.push_str(&line[copied..]);
    out
}

pub fn write(level: &str, message: &str) {
    if LOG_FILE.get().is_none() {
        init(&crate::config::data_dir());
    }
    if let Some(lock) = LOG_FILE.get() {
        if let Ok(mut file) = lock.lock() {
            // Redaction is applied here, to every line, so no caller can
            // bypass it.
            let line = redact(&format_line(&timestamp_now(), level, message));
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
    fn redacts_password_equals() {
        assert_eq!(
            redact("login password=hunter2 done"),
            "login password=*** done"
        );
        assert_eq!(redact("PASSWORD=abc123"), "PASSWORD=***");
    }

    #[test]
    fn redacts_token_colon() {
        assert_eq!(redact("token: abc123 end"), "token: *** end");
        assert_eq!(
            redact("hdr \"Authorization: Bearer xyz\""),
            "hdr \"Authorization: ***\""
        );
    }

    #[test]
    fn redacts_bearer_and_basic() {
        assert_eq!(
            redact("Authorization: Bearer abc.def.ghi"),
            "Authorization: ***"
        );
        assert_eq!(redact("auth Bearer tok123, next"), "auth Bearer ***, next");
        assert_eq!(redact("Basic dXNlcjpwYXNz rest"), "Basic *** rest");
    }

    #[test]
    fn redacts_url_query_params() {
        assert_eq!(
            redact("GET https://x.test/cb?token=abc123&model=llama HTTP/1.1"),
            "GET https://x.test/cb?token=***&model=llama HTTP/1.1"
        );
        assert_eq!(
            redact("u?model=a&api_key=sekrit&x=1"),
            "u?model=a&api_key=***&x=1"
        );
    }

    #[test]
    fn redacts_quoted_and_spaced_values() {
        assert_eq!(
            redact("api_key = \"my secret key\" tail"),
            "api_key = \"***\" tail"
        );
        assert_eq!(redact("secret: 'shh' end"), "secret: '***' end");
        assert_eq!(redact("cookie=abc; other=1"), "cookie=***; other=1");
    }

    #[test]
    fn redacts_escaped_quotes_fully() {
        // The \" inside the value must not end the scan: without the
        // escape check, the tail `def` would leak unredacted.
        assert_eq!(
            redact("api_key=\"abc\\\"def\" tail"),
            "api_key=\"***\" tail"
        );
        assert_eq!(redact("secret='it\\'s shh' end"), "secret='***' end");
        // An EVEN backslash run means the quote really terminates.
        assert_eq!(redact("token=\"abc\\\\\" tail"), "token=\"***\" tail");
        // Key-value secret (JSON-style payload in a log line) with an
        // escaped quote in the middle of the quoted value.
        assert_eq!(
            redact("cfg token: \"a\\\"b\" end"),
            "cfg token: \"***\" end"
        );
    }

    #[test]
    fn normal_lines_unchanged() {
        let line =
            "chat send: prompt_len=42 endpoint=https://chatjimmy.ai/api/chat model=llama3.1-8B";
        assert_eq!(redact(line), line);
        let ts = "2026-12-01 19:21:09.599 [INFO] popup shown (reason: launch)";
        assert_eq!(redact(ts), ts);
        let auth_word = "the author field is not a credential";
        assert_eq!(redact(auth_word), auth_word);
    }

    #[test]
    fn civil_dates() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(10_957), (2000, 1, 1));
        assert_eq!(civil_from_days(19_723), (2024, 1, 1));
        assert_eq!(civil_from_days(19_782), (2024, 2, 29));
    }
}
