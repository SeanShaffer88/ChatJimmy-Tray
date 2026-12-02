#![cfg_attr(windows, windows_subsystem = "windows")]

//! ChatJimmy Tray — entry point and module wiring only (v0.2.0
//! modularization). The Win32 windowing/message loop lives in
//! `window`, HKCU Run autostart in `autostart`, CLI parsing in
//! `cli`, HTTP in `client`, persistence in `config`, the Direct2D
//! renderer in `renderer`, the tray icon in `tray`, and the local
//! redacting session logger in `log`.

#[cfg(windows)]
mod autostart;
mod cli;
mod client;
mod config;
mod log;
#[cfg(windows)]
mod renderer;
#[cfg(windows)]
mod tray;
#[cfg(windows)]
mod window;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[cfg(not(windows))]
fn main() {
    cli::run_non_windows();
}

#[cfg(windows)]
fn main() {
    // Attach to parent console so --help / --headless output is visible
    // when launched from a terminal despite the windows subsystem.
    let args: Vec<String> = std::env::args().collect();
    let needs_console = args.iter().any(|a| {
        a == "--help"
            || a == "-h"
            || a == "--headless"
            || a == "-p"
            || a == "--clean"
            || a == "--uninstall"
            || a == "--set-autostart"
            || a == "--set-start-minimized"
    });
    if needs_console {
        unsafe {
            windows_sys::Win32::System::Console::AttachConsole(u32::MAX);
        }
    }
    window::run();
    // Covers fatal early returns from run() that never reached the
    // message loop (e.g. window creation failure). Once-guarded, and
    // FATAL is only ever set on the GUI path, so CLI runs skip this.
    if log::is_fatal() {
        log::open_log_in_editor();
    }
}
