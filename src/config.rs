use crate::client::ChatMessage;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Per-field `#[serde(default)]` (v0.2.2 redundancy): a config missing
/// any one field — written by an older build, or hand-edited — fills
/// that field from `Default` instead of failing the whole parse and
/// resetting every setting.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub endpoint: String,
    pub model: String,
    pub system_prompt: String,
    pub top_k: u32,
    pub save_history: bool,
    pub hide_on_focus_loss: bool,
    /// v0.1.8: start in the tray without showing the popup at launch.
    pub start_minimized: bool,
    pub popup_width: i32,
    pub popup_height: i32,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            endpoint: "https://chatjimmy.ai/api/chat".to_string(),
            model: "llama3.1-8B".to_string(),
            system_prompt: String::new(),
            top_k: 8,
            save_history: false,
            hide_on_focus_loss: true,
            start_minimized: false,
            popup_width: 390,
            popup_height: 520,
        }
    }
}

pub fn data_dir() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            return parent.join("data");
        }
    }
    PathBuf::from("data")
}

pub fn config_path(dir: &Path) -> PathBuf {
    dir.join("config.toml")
}

#[allow(dead_code)]
pub fn history_path(dir: &Path) -> PathBuf {
    dir.join("history.json")
}

/// Rolling backup kept beside a state file: `config.toml.bak`,
/// `history.json.bak`. Written on every save from the *previous valid*
/// contents, so a later corrupt main file can be recovered from it.
pub fn backup_path(target: &Path) -> PathBuf {
    sibling_with_suffix(target, "bak")
}

/// Quarantine for a corrupt state file that no backup could recover:
/// `config.toml.bad`, `history.json.bad`. The bytes are preserved for
/// inspection/repair instead of being silently overwritten.
pub fn bad_path(target: &Path) -> PathBuf {
    sibling_with_suffix(target, "bad")
}

fn sibling_with_suffix(target: &Path, suffix: &str) -> PathBuf {
    let name = target
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".to_string());
    target.with_file_name(format!("{name}.{suffix}"))
}

fn parse_config(raw: &str) -> Option<AppConfig> {
    toml::from_str::<AppConfig>(raw).ok().map(|mut cfg| {
        cfg.popup_width = cfg.popup_width.clamp(300, 900);
        cfg.popup_height = cfg.popup_height.clamp(320, 1100);
        cfg.top_k = cfg.top_k.clamp(1, 64);
        cfg
    })
}

fn parse_history(raw: &str) -> Option<Vec<ChatMessage>> {
    serde_json::from_str::<Vec<ChatMessage>>(raw).ok()
}

/// Snapshot the current contents of `target` to its `.bak` — but only
/// when they still parse. Copying a corrupt file over the last good
/// backup would destroy the very copy recovery depends on.
fn backup_valid(target: &Path, valid: impl Fn(&str) -> bool) {
    if let Ok(raw) = fs::read_to_string(target) {
        if valid(&raw) {
            let _ = write_atomic(&backup_path(target), raw.as_bytes());
        }
    }
}

/// Move a corrupt file aside to its `.bad` quarantine (best effort:
/// rename, falling back to copy so the bytes survive either way).
fn quarantine(target: &Path) {
    let bad = bad_path(target);
    let renamed = fs::rename(target, &bad).is_ok();
    if !renamed && fs::copy(target, &bad).is_ok() {
        let _ = fs::remove_file(target);
    }
}

/// Remove leftover atomic-write temp files for `base_name` left by a
/// crashed/killed run. Temps carry the writer's pid; temps belonging
/// to this live process are never touched.
fn sweep_stale_temps(dir: &Path, base_name: &str) {
    let prefix = format!("{base_name}.");
    let own = format!(".{}.", std::process::id());
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with(&prefix) && name.ends_with(".tmp") && !name.contains(&own) {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
}

pub fn load_or_create_config(dir: &Path) -> AppConfig {
    let _ = fs::create_dir_all(dir);
    let path = config_path(dir);
    sweep_stale_temps(dir, "config.toml");
    if path.exists() {
        match fs::read_to_string(&path) {
            Ok(raw) => {
                if let Some(cfg) = parse_config(&raw) {
                    return cfg;
                }
            }
            Err(e) => {
                crate::log::warn(&format!("config unreadable ({e}); trying backup"));
            }
        }
        // Main file present but unusable: recover from the rolling
        // backup before falling back to defaults.
        if let Some(cfg) = recover_config_from_backup(dir) {
            crate::log::warn("config recovered from config.toml.bak");
            return cfg;
        }
        crate::log::warn("config corrupt and no valid backup; quarantined to config.toml.bad");
        quarantine(&path);
    } else if let Some(cfg) = recover_config_from_backup(dir) {
        // Main file vanished (interrupted cleanup, roaming profile):
        // the backup is still a complete config.
        crate::log::warn("config missing; recovered from config.toml.bak");
        return cfg;
    }
    let cfg = AppConfig::default();
    if let Ok(encoded) = toml::to_string_pretty(&cfg) {
        let _ = write_atomic(&path, encoded.as_bytes());
    }
    cfg
}

/// Parse `config.toml.bak`; when valid, restore it over the main file
/// (without touching the backup itself) and return it.
fn recover_config_from_backup(dir: &Path) -> Option<AppConfig> {
    let bak = backup_path(&config_path(dir));
    let raw = fs::read_to_string(&bak).ok()?;
    let cfg = parse_config(&raw)?;
    let _ = write_atomic(&config_path(dir), raw.as_bytes());
    Some(cfg)
}

/// Persist the config (atomic write, same as the create path). Used by
/// the tray-menu toggles and the --set-start-minimized CLI. The previous
/// valid config is first snapshotted to `config.toml.bak`.
pub fn save_config(dir: &Path, cfg: &AppConfig) -> std::io::Result<()> {
    let _ = fs::create_dir_all(dir);
    match toml::to_string_pretty(cfg) {
        Ok(encoded) => {
            backup_valid(&config_path(dir), |raw| parse_config(raw).is_some());
            write_atomic(&config_path(dir), encoded.as_bytes())
        }
        Err(e) => Err(std::io::Error::new(std::io::ErrorKind::InvalidData, e)),
    }
}

#[allow(dead_code)]
pub fn load_history(dir: &Path) -> Vec<ChatMessage> {
    let path = history_path(dir);
    sweep_stale_temps(dir, "history.json");
    if path.exists() {
        if let Ok(raw) = fs::read_to_string(&path) {
            if let Some(msgs) = parse_history(&raw) {
                return msgs;
            }
        }
        if let Some(msgs) = recover_history_from_backup(dir) {
            crate::log::warn("history recovered from history.json.bak");
            return msgs;
        }
        crate::log::warn("history corrupt and no valid backup; quarantined to history.json.bad");
        quarantine(&path);
        return Vec::new();
    }
    recover_history_from_backup(dir).unwrap_or_default()
}

fn recover_history_from_backup(dir: &Path) -> Option<Vec<ChatMessage>> {
    let bak = backup_path(&history_path(dir));
    let raw = fs::read_to_string(&bak).ok()?;
    let msgs = parse_history(&raw)?;
    let _ = write_atomic(&history_path(dir), raw.as_bytes());
    Some(msgs)
}

#[allow(dead_code)]
pub fn save_history(dir: &Path, messages: &[ChatMessage]) {
    let _ = fs::create_dir_all(dir);
    let path = history_path(dir);
    if let Ok(encoded) = serde_json::to_string_pretty(messages) {
        backup_valid(&path, |raw| parse_history(raw).is_some());
        let _ = write_atomic(&path, encoded.as_bytes());
    }
}

pub fn clean_local_data(dir: &Path) -> std::io::Result<()> {
    if dir.exists() {
        fs::remove_dir_all(dir)?;
    }
    Ok(())
}

/// Counter for unique atomic-write temp names (see `write_atomic`).
static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

pub fn write_atomic(target: &Path, contents: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)?;
    }
    // Unique temp file in the SAME directory (so the rename stays on
    // one volume): the old fixed `.tmp` name could collide when two
    // writers raced the same target.
    let file_name = target
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".to_string());
    let n = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp = target.with_file_name(format!("{file_name}.{}.{n}.tmp", std::process::id()));
    {
        let mut file = fs::File::create(&tmp)?;
        file.write_all(contents)?;
        file.sync_all()?;
    }
    // Rename with brief retries: on Windows the target can be
    // momentarily locked (antivirus scan, a second instance reading),
    // which used to fail the whole save on the first attempt.
    let mut attempt = 0;
    loop {
        match fs::rename(&tmp, target) {
            Ok(()) => return Ok(()),
            Err(e) => {
                attempt += 1;
                if attempt >= 5 {
                    let _ = fs::remove_file(&tmp);
                    return Err(e);
                }
                std::thread::sleep(std::time::Duration::from_millis(25 * attempt));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("chatjimmy_tray_test_{name}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn config_round_trip_and_atomic_write() {
        let dir = test_dir("roundtrip");
        let cfg = load_or_create_config(&dir);
        assert_eq!(cfg.endpoint, "https://chatjimmy.ai/api/chat");
        assert_eq!(cfg.model, "llama3.1-8B");
        assert_eq!(cfg.top_k, 8);
        assert!(config_path(&dir).exists());
        let cfg2 = load_or_create_config(&dir);
        assert_eq!(cfg2.popup_width, cfg.popup_width);
        // atomic write replaces contents cleanly
        let target = dir.join("probe.txt");
        write_atomic(&target, b"one").unwrap();
        write_atomic(&target, b"two").unwrap();
        assert_eq!(fs::read_to_string(&target).unwrap(), "two");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn partial_config_fills_field_defaults() {
        let dir = test_dir("partial");
        fs::write(
            config_path(&dir),
            "endpoint = \"https://example.test/chat\"\n",
        )
        .unwrap();
        let cfg = load_or_create_config(&dir);
        assert_eq!(cfg.endpoint, "https://example.test/chat");
        assert_eq!(cfg.model, "llama3.1-8B");
        assert_eq!(cfg.top_k, 8);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_config_recovers_from_backup() {
        let dir = test_dir("recover");
        let mut cfg = AppConfig::default();
        cfg.model = "model-a".to_string();
        save_config(&dir, &cfg).unwrap();
        cfg.model = "model-b".to_string();
        save_config(&dir, &cfg).unwrap(); // .bak now holds model-a
        fs::write(config_path(&dir), "this is = = not toml [[[").unwrap();
        let loaded = load_or_create_config(&dir);
        assert_eq!(loaded.model, "model-a");
        // main file restored to the valid backup contents
        assert!(parse_config(&fs::read_to_string(config_path(&dir)).unwrap()).is_some());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_config_without_backup_is_quarantined() {
        let dir = test_dir("quarantine");
        fs::write(config_path(&dir), "garbage = = =").unwrap();
        let cfg = load_or_create_config(&dir);
        assert_eq!(cfg.model, "llama3.1-8B"); // defaults
        let bad = fs::read_to_string(bad_path(&config_path(&dir))).unwrap();
        assert!(bad.contains("garbage")); // bytes preserved, not overwritten
        assert!(parse_config(&fs::read_to_string(config_path(&dir)).unwrap()).is_some());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_history_recovers_then_quarantines() {
        let dir = test_dir("history");
        let msgs = vec![ChatMessage {
            role: "user".to_string(),
            content: "hello".to_string(),
        }];
        save_history(&dir, &msgs);
        save_history(&dir, &msgs); // second save snapshots the first to .bak
        fs::write(history_path(&dir), "{not json").unwrap();
        let loaded = load_history(&dir);
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].content, "hello");
        // now corrupt both main and backup: quarantine, empty history
        fs::write(history_path(&dir), "{not json").unwrap();
        fs::write(backup_path(&history_path(&dir)), "{also bad").unwrap();
        assert!(load_history(&dir).is_empty());
        assert!(bad_path(&history_path(&dir)).exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn stale_temps_from_dead_pids_are_swept() {
        let dir = test_dir("sweep");
        let stale = dir.join("config.toml.999999.0.tmp");
        fs::write(&stale, "partial").unwrap();
        let _ = load_or_create_config(&dir);
        assert!(!stale.exists());
        let _ = fs::remove_dir_all(&dir);
    }
}
