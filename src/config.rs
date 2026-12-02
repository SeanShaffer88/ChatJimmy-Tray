use crate::client::ChatMessage;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub endpoint: String,
    pub model: String,
    pub system_prompt: String,
    pub top_k: u32,
    pub save_history: bool,
    pub hide_on_focus_loss: bool,
    /// v0.1.8: start in the tray without showing the popup at launch.
    /// `#[serde(default)]` so config files written before this field
    /// existed still parse instead of resetting to defaults.
    #[serde(default)]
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

pub fn load_or_create_config(dir: &Path) -> AppConfig {
    let _ = fs::create_dir_all(dir);
    let path = config_path(dir);
    if let Ok(raw) = fs::read_to_string(&path) {
        if let Ok(mut cfg) = toml::from_str::<AppConfig>(&raw) {
            cfg.popup_width = cfg.popup_width.clamp(300, 900);
            cfg.popup_height = cfg.popup_height.clamp(320, 1100);
            cfg.top_k = cfg.top_k.clamp(1, 64);
            return cfg;
        }
    }
    let cfg = AppConfig::default();
    if let Ok(encoded) = toml::to_string_pretty(&cfg) {
        let _ = write_atomic(&path, encoded.as_bytes());
    }
    cfg
}

/// Persist the config (atomic write, same as the create path). Used by
/// the tray-menu toggles and the --set-start-minimized CLI.
pub fn save_config(dir: &Path, cfg: &AppConfig) -> std::io::Result<()> {
    let _ = fs::create_dir_all(dir);
    match toml::to_string_pretty(cfg) {
        Ok(encoded) => write_atomic(&config_path(dir), encoded.as_bytes()),
        Err(e) => Err(std::io::Error::new(std::io::ErrorKind::InvalidData, e)),
    }
}

#[allow(dead_code)]
pub fn load_history(dir: &Path) -> Vec<ChatMessage> {
    let path = history_path(dir);
    match fs::read_to_string(&path) {
        Ok(raw) => serde_json::from_str::<Vec<ChatMessage>>(&raw).unwrap_or_default(),
        Err(_) => Vec::new(),
    }
}

#[allow(dead_code)]
pub fn save_history(dir: &Path, messages: &[ChatMessage]) {
    let _ = fs::create_dir_all(dir);
    let path = history_path(dir);
    if let Ok(encoded) = serde_json::to_string_pretty(messages) {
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
    if let Err(e) = fs::rename(&tmp, target) {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_round_trip_and_atomic_write() {
        let dir = std::env::temp_dir().join(format!("chatjimmy_tray_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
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
}
