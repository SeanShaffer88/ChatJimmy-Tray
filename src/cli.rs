//! Command-line flag parsing and dispatch (v0.2.0: extracted from
//! main.rs). Covers --help, --clean, --headless, and the v0.1.8
//! settings-only flags (--set-autostart / --set-start-minimized),
//! which touch only the registry + the config file — no GUI, no
//! single-instance lock — so the NSIS installer can invoke them
//! while another instance is running.

#[cfg(windows)]
use crate::autostart::{autostart_enabled, set_autostart};
use crate::client::{send_chat, ChatMessage};
use crate::config::{clean_local_data, data_dir, load_or_create_config};
use crate::VERSION;

pub fn help_text() -> String {
    format!(
        "ChatJimmy Tray v{VERSION}\n\
         Usage:\n  \
           chatjimmy-tray.exe                     Run tray popup client\n  \
           chatjimmy-tray.exe --headless \"...\"    Send single prompt via CLI\n  \
           chatjimmy-tray.exe --set-autostart on|off       Start with Windows (HKCU Run key)\n  \
           chatjimmy-tray.exe --set-start-minimized on|off Start minimized in the tray\n  \
           chatjimmy-tray.exe --clean             Remove local data/ directory\n\
         The two --set-* flags only change settings (no GUI, no single-instance\n\
         lock) and may be combined in one invocation; each prints its result.\n\
         Log file (local only, no telemetry): {}",
        crate::log::log_path(&data_dir()).display()
    )
}

/// v0.1.8: value following a `--set-*` flag, if the flag is present.
fn settings_flag_value(args: &[String], flag: &str) -> Option<Option<String>> {
    args.iter()
        .position(|a| a == flag)
        .map(|pos| args.get(pos + 1).cloned())
}

/// Parse an `on|off` settings value; None = invalid.
fn parse_on_off(raw: &str) -> Option<bool> {
    match raw {
        "on" => Some(true),
        "off" => Some(false),
        _ => None,
    }
}

/// Apply `start_minimized` to the config in the app's data dir and
/// return the resulting state. Touches only the config file — no GUI,
/// no single-instance lock — so the installer can call it directly.
fn apply_start_minimized(on: bool) -> Result<bool, String> {
    let dir = data_dir();
    let mut cfg = load_or_create_config(&dir);
    cfg.start_minimized = on;
    crate::config::save_config(&dir, &cfg).map_err(|e| format!("saving config failed: {e}"))?;
    Ok(cfg.start_minimized)
}

pub fn run_headless_prompt(prompt: &str) -> i32 {
    let dir = data_dir();
    crate::log::init(&dir);
    let cfg = load_or_create_config(&dir);
    crate::log::info(&format!(
        "headless run: prompt_len={} endpoint={} model={}",
        prompt.chars().count(),
        cfg.endpoint,
        cfg.model
    ));
    let msgs = vec![ChatMessage {
        role: "user".to_string(),
        content: prompt.to_string(),
    }];
    match send_chat(
        &cfg.endpoint,
        &cfg.model,
        &cfg.system_prompt,
        cfg.top_k,
        &msgs,
    ) {
        Ok(reply) => {
            crate::log::info(&format!("headless reply: len={}", reply.chars().count()));
            println!("{reply}");
            0
        }
        Err(err) => {
            crate::log::error(&format!("headless error: {err}"));
            eprintln!("{err}");
            1
        }
    }
}

/// Result of the Windows early-args pass: `Handled` = a CLI path ran
/// and `window::run` must return without starting the GUI; `Gui` =
/// continue into GUI startup. The --set-* and --headless paths exit
/// the process directly and never return.
#[cfg(windows)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EarlyArgs {
    Handled,
    Gui,
}

#[cfg(windows)]
pub fn process_early_args(args: &[String]) -> EarlyArgs {
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("{}", help_text());
        return EarlyArgs::Handled;
    }
    if args.iter().any(|a| a == "--clean" || a == "--uninstall") {
        crate::log::info("clean requested: removing local data directory");
        let _ = clean_local_data(&data_dir());
        return EarlyArgs::Handled;
    }
    if args
        .iter()
        .any(|a| a == "--set-autostart" || a == "--set-start-minimized")
    {
        // v0.1.8: settings-only invocation. Runs BEFORE the crash
        // handlers and the single-instance mutex (window::run calls
        // this first): these flags only touch the registry + the
        // config file, so the NSIS installer can apply its options
        // page by running the freshly installed exe even while
        // another instance runs.
        let mut exit_code = 0;
        if let Some(raw) = settings_flag_value(args, "--set-autostart") {
            match raw.as_deref().and_then(parse_on_off) {
                Some(on) => match set_autostart(on) {
                    Ok(()) => println!(
                        "autostart={}",
                        if autostart_enabled() { "on" } else { "off" }
                    ),
                    Err(e) => {
                        eprintln!("{e}");
                        exit_code = 1;
                    }
                },
                None => {
                    eprintln!("--set-autostart expects on|off");
                    exit_code = 2;
                }
            }
        }
        if let Some(raw) = settings_flag_value(args, "--set-start-minimized") {
            match raw.as_deref().and_then(parse_on_off) {
                Some(on) => match apply_start_minimized(on) {
                    Ok(state) => {
                        crate::log::info(&format!(
                            "start_minimized: {} (via CLI)",
                            if state { "enabled" } else { "disabled" }
                        ));
                        println!("start_minimized={}", if state { "on" } else { "off" });
                    }
                    Err(e) => {
                        eprintln!("{e}");
                        exit_code = 1;
                    }
                },
                None => {
                    eprintln!("--set-start-minimized expects on|off");
                    exit_code = 2;
                }
            }
        }
        std::process::exit(exit_code);
    }
    if let Some(pos) = args.iter().position(|a| a == "--headless" || a == "-p") {
        let prompt = args.get(pos + 1).cloned().unwrap_or_else(|| {
            args.iter()
                .skip(pos + 1)
                .cloned()
                .collect::<Vec<_>>()
                .join(" ")
        });
        if prompt.trim().is_empty() {
            eprintln!("Missing prompt after --headless");
            std::process::exit(2);
        }
        std::process::exit(run_headless_prompt(prompt.trim()));
    }
    EarlyArgs::Gui
}

/// Non-Windows entry: the GUI is Windows-only, so this platform gets
/// the CLI paths only (identical dispatch to the pre-v0.2.0 main).
#[cfg(not(windows))]
pub fn run_non_windows() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("{}", help_text());
        return;
    }
    if args
        .iter()
        .any(|a| a == "--set-autostart" || a == "--set-start-minimized")
    {
        // Settings-only invocation (v0.1.8). Autostart lives in the
        // Windows registry and cannot be applied on this platform.
        if args.iter().any(|a| a == "--set-autostart") {
            eprintln!("--set-autostart is only supported on Windows");
            std::process::exit(2);
        }
        match settings_flag_value(&args, "--set-start-minimized") {
            Some(Some(raw)) => match parse_on_off(&raw) {
                Some(on) => match apply_start_minimized(on) {
                    Ok(state) => {
                        println!("start_minimized={}", if state { "on" } else { "off" });
                        return;
                    }
                    Err(e) => {
                        eprintln!("{e}");
                        std::process::exit(1);
                    }
                },
                None => {
                    eprintln!("--set-start-minimized expects on|off");
                    std::process::exit(2);
                }
            },
            _ => {
                eprintln!("--set-start-minimized expects on|off");
                std::process::exit(2);
            }
        }
    }
    if args.iter().any(|a| a == "--clean" || a == "--uninstall") {
        let _ = clean_local_data(&data_dir());
        return;
    }
    if let Some(pos) = args.iter().position(|a| a == "--headless" || a == "-p") {
        let prompt = args.get(pos + 1).cloned().unwrap_or_default();
        if prompt.trim().is_empty() {
            eprintln!("Missing prompt after --headless");
            std::process::exit(2);
        }
        std::process::exit(run_headless_prompt(prompt.trim()));
    }
    eprintln!("ChatJimmy Tray GUI is Windows-only; use --headless on this platform.");
}
