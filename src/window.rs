//! Win32 windowing and message loop (v0.2.0: extracted from
//! main.rs, which is now entry + module wiring only). Owns AppState,
//! the popup window, the tray-menu command glue, and the chat
//! submit/reply plumbing.
//!
//! v0.2.0 also removed the v0.1.7/v0.1.8 WH_KEYBOARD_LL fallback
//! hook entirely: typing relies on the standard WM_KEYDOWN /
//! WM_SYSKEYDOWN + WM_CHAR path, with show_popup and every
//! WM_LBUTTONDOWN explicitly activating + focusing the popup
//! (SetForegroundWindow + SetFocus, no state lock held).

use crate::autostart::{autostart_enabled, set_autostart};
use crate::client::{send_chat, ChatMessage};
use crate::config::{
    data_dir, load_history, load_or_create_config, save_config, save_history, AppConfig,
};
use crate::renderer::{self, compute_hitboxes, Renderer};
use crate::tray::{
    self, is_tray_click_toggle, is_tray_right_click, TrayIcon, CMD_TRAY_AUTOSTART, CMD_TRAY_CLEAR,
    CMD_TRAY_CONFIG, CMD_TRAY_EXIT, CMD_TRAY_LOG, CMD_TRAY_START_MIN, CMD_TRAY_TOGGLE, WM_TRAYICON,
};
use crate::VERSION;
use std::path::PathBuf;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use windows_sys::Win32::Foundation::{GetLastError, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
    DWMWCP_ROUND,
};
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, InvalidateRect, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows_sys::Win32::System::Diagnostics::Debug::{
    SetUnhandledExceptionFilter, EXCEPTION_POINTERS,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::{
    CreateMutexW, GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
};
use windows_sys::Win32::UI::HiDpi::{
    GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetFocus, GetKeyState, SetFocus, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_BACK,
    VK_CONTROL, VK_ESCAPE, VK_RETURN, VK_SHIFT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetClientRect, GetCursorPos,
    GetForegroundWindow, GetMessageW, GetWindowLongPtrW, IsWindowVisible, KillTimer, LoadCursorW,
    LoadIconW, PostMessageW, PostQuitMessage, RegisterClassExW, RegisterWindowMessageW,
    SetForegroundWindow, SetTimer, SetWindowLongPtrW, SetWindowPos, ShowWindow, TranslateMessage,
    CREATESTRUCTW, CW_USEDEFAULT, GWLP_USERDATA, HTCAPTION, HWND_TOPMOST, IDC_ARROW, MA_ACTIVATE,
    MSG, SWP_NOACTIVATE, SWP_NOZORDER, SW_HIDE, SW_SHOW, WHEEL_DELTA, WM_CHAR, WM_CLOSE,
    WM_COMMAND, WM_CREATE, WM_DESTROY, WM_DPICHANGED, WM_KEYDOWN, WM_KILLFOCUS, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCHITTEST, WM_PAINT,
    WM_SETFOCUS, WM_SIZE, WM_SYSKEYDOWN, WM_TIMER, WNDCLASSEXW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_POPUP,
};

pub const WM_CHAT_REPLY: u32 = 0x0400 + 101;
pub const WM_CHAT_ERROR: u32 = 0x0400 + 102;

/// Typed WM_CHAT_ERROR payload (v0.2.0): replaces the old
/// separator-packed String. Boxed by the worker thread
/// (Box::into_raw) and reclaimed by the handler (Box::from_raw).
/// The message's wparam carries the request_id it belongs to.
pub struct ChatErrorMsg {
    draft: String,
    error: String,
}

const TIMER_HIDE_DEBOUNCE: usize = 1;
const TIMER_CARET: usize = 2;
/// WM_MOUSELEAVE (0x02A3). The named const lives under the
/// Win32_UI_Controls feature in windows-sys 0.59, which this crate
/// does not enable; spelled out to avoid a feature addition for a
/// single message id.
const WM_MOUSELEAVE_MSG: u32 = 0x02A3;
/// winres embeds the app icon (assets/icon.ico) as resource id 1.
const IDI_APP: u16 = 1;
static FIRST_TRAY_CALLBACK: AtomicBool = AtomicBool::new(false);
// v0.1.5 input-path diagnostics (bounded so they cannot flood):
static NCHITTEST_LOG_COUNT: AtomicU32 = AtomicU32::new(0);
static FIRST_WINDOW_MOUSEMOVE: AtomicBool = AtomicBool::new(false);
static INSIDE_EXCEPTION_FILTER: AtomicBool = AtomicBool::new(false);
static RENDERER_FATAL_LOGGED: AtomicBool = AtomicBool::new(false);

/// Last-resort crash reporting: if the process dies from an
/// unhandled SEH exception, append the exception code to run.log,
/// flag the run fatal, and open run.log in the default editor, then
/// let the default termination proceed (EXCEPTION_CONTINUE_SEARCH).
/// Kept minimal: no state lock, only the leaf logger + ShellExecute.
unsafe extern "system" fn unhandled_exception_filter(info: *const EXCEPTION_POINTERS) -> i32 {
    if INSIDE_EXCEPTION_FILTER.swap(true, Ordering::SeqCst) {
        return 0;
    }
    let code: u32 = if !info.is_null() && !(*info).ExceptionRecord.is_null() {
        (*(*info).ExceptionRecord).ExceptionCode as u32
    } else {
        0
    };
    crate::log::mark_fatal(&format!("unhandled exception: code=0x{code:08X}"));
    crate::log::open_log_in_editor();
    0 // EXCEPTION_CONTINUE_SEARCH
}

/// Install the panic hook + SEH filter. GUI mode only — called from
/// `run()` after the CLI arg paths have been handled, so headless /
/// --help / --clean runs never open an editor. The release profile is
/// panic=abort, so the panic hook itself must open the log: control
/// may never return to the end of `run()`.
fn install_crash_handlers() {
    std::panic::set_hook(Box::new(|info| {
        let payload = if let Some(s) = info.payload().downcast_ref::<&str>() {
            (*s).to_string()
        } else if let Some(s) = info.payload().downcast_ref::<String>() {
            s.clone()
        } else {
            "<unknown payload>".to_string()
        };
        let location = info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
            .unwrap_or_else(|| "<unknown location>".to_string());
        crate::log::mark_fatal(&format!("panic: {payload} at {location}"));
        crate::log::open_log_in_editor();
    }));
    unsafe {
        SetUnhandledExceptionFilter(Some(unhandled_exception_filter));
    }
    crate::log::info("crash handlers installed (panic hook + SEH filter)");
}

// LOCK DISCIPLINE (the v0.1.0 freeze was a violation of this rule):
// Never hold the state lock across a Win32 call that can send or
// dispatch a message (ShowWindow, SetFocus, SetForegroundWindow,
// SetWindowPos, TrackPopupMenu, ShellExecuteW, ...). Such calls
// synchronously re-enter wnd_proc (WM_SETFOCUS / WM_KILLFOCUS /
// WM_COMMAND), whose handlers lock the same non-reentrant Mutex.
// Every handler therefore follows: lock briefly -> read/update plain
// state + decide -> DROP the lock -> perform Win32 calls.
// (Shell_NotifyIconW and InvalidateRect do not dispatch messages to
// this window; brief use under a short lock is safe where noted.)

pub struct AppState {
    data_dir: PathBuf,
    config: AppConfig,
    messages: Vec<ChatMessage>,
    input: String,
    sending: bool,
    status_msg: Option<String>,
    scroll_offset: f32,
    input_focused: bool,
    /// v0.2.0: monotonic chat request counter. Incremented on every
    /// submit and on clear_conversation; WM_CHAT_REPLY / WM_CHAT_ERROR
    /// carry the id in wparam and are ignored when it no longer
    /// matches, so a late reply can never resurrect a cleared
    /// conversation.
    request_id: u64,
    /// v0.2.0: set just before opening an external editor
    /// (Open Log File / Open Config). The focus loss that follows is
    /// expected, so WM_KILLFOCUS / TIMER_HIDE_DEBOUNCE consume this
    /// flag instead of hiding the popup (the pre-v0.2.0 race).
    suppress_focus_hide: bool,
    /// v0.2.0: true while the tray context menu (TrackPopupMenu) is
    /// up. Its modal loop dispatches messages, and focus churn from
    /// the menu must not start or consume a focus-loss hide either.
    /// Separate from suppress_focus_hide because menu commands
    /// dispatch DURING the menu and can set that flag themselves.
    menu_open: bool,
    /// v0.1.7 pointer feedback: hovered element (renderer::HOVER_*).
    hover: u8,
    /// v0.1.7: Send is visually pressed between LBUTTONDOWN/UP.
    pressed_send: bool,
    /// v0.1.7: caret blink phase (TIMER_CARET toggles while focused).
    caret_on: bool,
    /// v0.1.9: message count at the last WM_PAINT that logged it;
    /// the paint arm logs `paint: drawing {n} message(s)` once per
    /// change so a field log proves bubbles are being painted.
    last_painted_count: usize,
    renderer: Option<Renderer>,
    tray: Option<TrayIcon>,
    taskbar_created_msg: u32,
}

impl AppState {
    fn new() -> Self {
        let dir = data_dir();
        let cfg = load_or_create_config(&dir);
        let messages = if cfg.save_history {
            load_history(&dir)
        } else {
            Vec::new()
        };
        Self {
            data_dir: dir,
            config: cfg,
            messages,
            input: String::new(),
            sending: false,
            status_msg: None,
            scroll_offset: 0.0,
            input_focused: true,
            request_id: 0,
            suppress_focus_hide: false,
            menu_open: false,
            hover: renderer::HOVER_NONE,
            pressed_send: false,
            caret_on: true,
            last_painted_count: 0,
            renderer: None,
            tray: None,
            taskbar_created_msg: 0,
        }
    }
    fn persist_if_enabled(&self) {
        if self.config.save_history {
            save_history(&self.data_dir, &self.messages);
        }
    }
}

fn position_above_tray(hwnd: HWND, width: i32, height: i32) {
    let mut pt = POINT { x: 0, y: 0 };
    unsafe { GetCursorPos(&mut pt) };
    let hmon = unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST) };
    let mut mi: MONITORINFO = unsafe { std::mem::zeroed() };
    mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
    let ok = unsafe { GetMonitorInfoW(hmon, &mut mi) };
    let work = if ok != 0 {
        mi.rcWork
    } else {
        RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1040,
        }
    };
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    let scale = if dpi == 0 { 1.0 } else { (dpi as f32) / 96.0 };
    let w = ((width as f32) * scale).round() as i32;
    let h = ((height as f32) * scale).round() as i32;
    let margin = (12.0 * scale).round() as i32;
    let x = (work.right - w - margin).max(work.left + margin);
    let y = (work.bottom - h - margin).max(work.top + margin);
    unsafe {
        SetWindowPos(hwnd, HWND_TOPMOST, x, y, w, h, SWP_NOACTIVATE);
    }
}

/// Win32-only popup show. Callers must NOT hold the state lock:
/// ShowWindow/SetFocus synchronously deliver WM_SETFOCUS.
fn show_popup(hwnd: HWND, width: i32, height: i32, reason: &str) {
    crate::log::info(&format!("popup shown (reason: {reason})"));
    unsafe { KillTimer(hwnd, TIMER_HIDE_DEBOUNCE) };
    // v0.1.7: caret blink while the popup is shown + focused.
    unsafe { SetTimer(hwnd, TIMER_CARET, 530, None) };
    position_above_tray(hwnd, width, height);
    // v0.1.5 diagnostic: prove activation actually landed — log the
    // BOOL results and whether this window owns foreground/focus.
    let (fg_ok, focus_ret, is_fg, is_focus) = unsafe {
        ShowWindow(hwnd, SW_SHOW);
        let fg_ok = SetForegroundWindow(hwnd);
        let focus_ret = SetFocus(hwnd);
        let is_fg = GetForegroundWindow() == hwnd;
        let is_focus = GetFocus() == hwnd;
        InvalidateRect(hwnd, null_mut(), 0);
        (fg_ok, focus_ret, is_fg, is_focus)
    };
    crate::log::info(&format!(
        "show activation: SetForegroundWindow={fg_ok} SetFocus_prev_null={} foreground_is_us={is_fg} focus_is_us={is_focus}",
        focus_ret.is_null()
    ));
}

/// Win32-only popup hide. Callers must NOT hold the state lock.
fn hide_popup(hwnd: HWND, reason: &str) {
    crate::log::info(&format!("popup hidden (reason: {reason})"));
    unsafe {
        KillTimer(hwnd, TIMER_HIDE_DEBOUNCE);
        KillTimer(hwnd, TIMER_CARET);
        ShowWindow(hwnd, SW_HIDE);
    }
}

fn do_show(state_mutex: &Mutex<AppState>, hwnd: HWND, reason: &str) {
    let (w, h) = {
        let mut g = state_mutex.lock().unwrap();
        g.input_focused = true;
        (g.config.popup_width, g.config.popup_height)
    };
    show_popup(hwnd, w, h, reason);
}

fn do_hide(state_mutex: &Mutex<AppState>, hwnd: HWND, reason: &str) {
    {
        let mut g = state_mutex.lock().unwrap();
        g.input_focused = false;
        // v0.1.7: pointer feedback does not survive a hide.
        g.hover = renderer::HOVER_NONE;
        g.pressed_send = false;
    }
    hide_popup(hwnd, reason);
}

fn toggle_popup(state_mutex: &Mutex<AppState>, hwnd: HWND, reason: &str) {
    if unsafe { IsWindowVisible(hwnd) } != 0 {
        do_hide(state_mutex, hwnd, reason);
    } else {
        do_show(state_mutex, hwnd, reason);
    }
}

/// Brief lock to update the tray tooltip. Shell_NotifyIconW does not
/// dispatch messages to this window, so this cannot re-enter wnd_proc.
fn update_tray_tooltip(state_mutex: &Mutex<AppState>, tip: &str) {
    if let Ok(g) = state_mutex.lock() {
        if let Some(tray) = &g.tray {
            tray.update_tooltip(tip);
        }
    }
}

fn submit_current_input(hwnd: HWND, state_mutex: &Mutex<AppState>) {
    struct Pending {
        endpoint: String,
        model: String,
        sys_prompt: String,
        top_k: u32,
        snapshot: Vec<ChatMessage>,
        draft: String,
        prompt_len: usize,
        request_id: u64,
    }
    let mut empty_submit = false;
    let pending = {
        let mut g = state_mutex.lock().unwrap();
        if g.sending {
            // v0.1.6: submit verdicts — the v0.1.5 field session
            // showed Send clicks silently no-oping on empty input.
            crate::log::info("submit: ignored (already sending)");
            None
        } else {
            let text = g.input.trim().to_string();
            if text.is_empty() {
                crate::log::info("submit: ignored (input empty)");
                // v0.1.7: visible verdict too — an empty Send click
                // previously changed nothing on screen at all.
                g.status_msg = Some("Type a message first".to_string());
                empty_submit = true;
                None
            } else {
                crate::log::info(&format!("submit: sending len={}", text.chars().count()));
                // Preserve draft on failure: keep a copy; on error it
                // is restored and the optimistic bubble dropped.
                let draft = g.input.clone();
                g.status_msg = None;
                g.input.clear();
                g.sending = true;
                g.messages.push(ChatMessage {
                    role: "user".to_string(),
                    content: text.clone(),
                });
                g.persist_if_enabled();
                g.scroll_offset = 1e6;
                // v0.2.0: claim a fresh request id; any reply or
                // error still in flight from an older id is stale
                // and will be ignored by its handler.
                g.request_id += 1;
                let request_id = g.request_id;
                Some(Pending {
                    endpoint: g.config.endpoint.clone(),
                    model: g.config.model.clone(),
                    sys_prompt: g.config.system_prompt.clone(),
                    top_k: g.config.top_k,
                    snapshot: g.messages.clone(),
                    draft,
                    prompt_len: text.chars().count(),
                    request_id,
                })
            }
        }
    };
    let Some(p) = pending else {
        if empty_submit {
            // Lock is released here; repaint so the status shows.
            unsafe { InvalidateRect(hwnd, null_mut(), 0) };
        }
        return;
    };
    crate::log::info(&format!(
        "chat send: prompt_len={} messages={}",
        p.prompt_len,
        p.snapshot.len()
    ));
    update_tray_tooltip(state_mutex, "ChatJimmy AI - Thinking...");
    unsafe { InvalidateRect(hwnd, null_mut(), 0) };
    let hwnd_raw = hwnd as isize;
    std::thread::spawn(move || {
        unsafe {
            SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
        }
        let target_hwnd = hwnd_raw as HWND;
        match send_chat(&p.endpoint, &p.model, &p.sys_prompt, p.top_k, &p.snapshot) {
            Ok(reply) => {
                crate::log::info(&format!("chat reply: len={}", reply.chars().count()));
                let boxed = Box::new(reply);
                unsafe {
                    PostMessageW(
                        target_hwnd,
                        WM_CHAT_REPLY,
                        p.request_id as WPARAM,
                        Box::into_raw(boxed) as LPARAM,
                    );
                }
            }
            Err(err) => {
                crate::log::error(&format!("chat error: {err}"));
                // Typed payload (v0.2.0): draft + error travel as a
                // struct, not a separator-packed string.
                let boxed = Box::new(ChatErrorMsg {
                    draft: p.draft.clone(),
                    error: err,
                });
                unsafe {
                    PostMessageW(
                        target_hwnd,
                        WM_CHAT_ERROR,
                        p.request_id as WPARAM,
                        Box::into_raw(boxed) as LPARAM,
                    );
                }
            }
        }
    });
}

fn clear_conversation(hwnd: HWND, state_mutex: &Mutex<AppState>) {
    {
        let mut g = state_mutex.lock().unwrap();
        // v0.2.0: invalidate any in-flight request — its late reply
        // or error arrives with the old id and is ignored.
        g.request_id += 1;
        g.messages.clear();
        g.status_msg = None;
        g.scroll_offset = 0.0;
        g.persist_if_enabled();
    }
    crate::log::info("conversation cleared");
    unsafe { InvalidateRect(hwnd, null_mut(), 0) };
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_CREATE {
        let cs = &*(lparam as *const CREATESTRUCTW);
        let state_ptr = cs.lpCreateParams as *mut Mutex<AppState>;
        if !state_ptr.is_null() {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_ptr as isize);
            let dark: i32 = 1;
            let corner: i32 = DWMWCP_ROUND;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
                &dark as *const i32 as *const std::ffi::c_void,
                std::mem::size_of::<i32>() as u32,
            );
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE as u32,
                &corner as *const i32 as *const std::ffi::c_void,
                std::mem::size_of::<i32>() as u32,
            );
        }
        return 0;
    }
    let user_data = GetWindowLongPtrW(hwnd, GWLP_USERDATA);
    let mutex_ptr = user_data as *mut Mutex<AppState>;
    if mutex_ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    // Raw pointer stored at WM_CREATE; do NOT reconstruct Arc per
    // message (the supplied Arc::from_raw + forget pattern risks
    // double-drop / UB on re-entrancy). The Arc is reclaimed once
    // after the message loop ends.
    let state_mutex = &*mutex_ptr;
    handle_with_state(hwnd, msg, wparam, lparam, state_mutex)
}

unsafe fn handle_with_state(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    state_mutex: &Mutex<AppState>,
) -> LRESULT {
    let taskbar_msg = {
        let g = state_mutex.lock().unwrap();
        g.taskbar_created_msg
    };
    if taskbar_msg != 0 && msg == taskbar_msg {
        crate::log::info("TaskbarCreated: re-registering tray icon");
        // Take the tray out so no lock is held across Shell_NotifyIconW.
        let taken = {
            let mut g = state_mutex.lock().unwrap();
            g.tray.take()
        };
        if let Some(mut tray) = taken {
            match tray.add() {
                Ok(()) => crate::log::info("tray NIM_ADD (TaskbarCreated): ok"),
                Err(e) => crate::log::error(&format!("tray NIM_ADD failed: {e}")),
            }
            let mut g = state_mutex.lock().unwrap();
            if g.tray.is_none() {
                g.tray = Some(tray);
            }
        }
        return 0;
    }
    match msg {
        WM_TRAYICON => {
            let mouse = tray::decode_tray_lparam(lparam);
            if !FIRST_TRAY_CALLBACK.swap(true, Ordering::SeqCst) {
                crate::log::info("first tray callback received (delivery proven)");
            }
            // WM_MOUSEMOVE (0x0200) is not logged per-callback: it
            // floods the log (hundreds of lines per hover). Every
            // other mouse message is logged.
            if mouse != 0x0200 {
                crate::log::info(&format!(
                    "tray callback: mouse_msg=0x{mouse:04X} ({}) wparam={wparam}",
                    tray::mouse_msg_name(mouse)
                ));
            }
            if is_tray_click_toggle(wparam, lparam) {
                toggle_popup(state_mutex, hwnd, "tray left-click");
            } else if is_tray_right_click(lparam) {
                crate::log::info("tray context menu opening");
                // Take the tray out of the state BEFORE TrackPopupMenu:
                // its modal loop dispatches WM_COMMAND, whose handler
                // locks the state mutex — holding it here deadlocked
                // v0.1.0. The tray is restored when the menu closes.
                let taken = {
                    let mut g = state_mutex.lock().unwrap();
                    // v0.2.0: while the menu is up, focus churn must
                    // not trigger a focus-loss hide (see menu_open).
                    g.menu_open = true;
                    g.tray.take()
                };
                if let Some(tray) = taken {
                    // v0.1.8: menu toggles show LIVE state —
                    // autostart from the registry, start_minimized
                    // from the config.
                    let start_min = {
                        let g = state_mutex.lock().unwrap();
                        g.config.start_minimized
                    };
                    tray.show_context_menu(autostart_enabled(), start_min);
                    let mut g = state_mutex.lock().unwrap();
                    g.menu_open = false;
                    if g.tray.is_none() {
                        g.tray = Some(tray);
                    }
                }
            }
            0
        }
        WM_COMMAND => {
            let cmd = wparam & 0xFFFF;
            crate::log::info(&format!(
                "tray menu command: id={cmd} ({})",
                tray::command_name(cmd)
            ));
            match cmd {
                CMD_TRAY_TOGGLE => toggle_popup(state_mutex, hwnd, "tray menu"),
                CMD_TRAY_CLEAR => clear_conversation(hwnd, state_mutex),
                CMD_TRAY_CONFIG => {
                    let dir = {
                        let mut g = state_mutex.lock().unwrap();
                        // v0.2.0: the editor takes focus next; that
                        // focus loss must not hide the popup.
                        g.suppress_focus_hide = true;
                        g.data_dir.clone()
                    };
                    let _ = load_or_create_config(&dir);
                    crate::log::open_with_default_app(&crate::config::config_path(&dir));
                }
                CMD_TRAY_LOG => {
                    let dir = {
                        let mut g = state_mutex.lock().unwrap();
                        g.suppress_focus_hide = true;
                        g.data_dir.clone()
                    };
                    crate::log::open_with_default_app(&crate::log::log_path(&dir));
                }
                CMD_TRAY_AUTOSTART => {
                    // v0.1.8: toggle the HKCU Run value (read live).
                    let target = !autostart_enabled();
                    if let Err(e) = set_autostart(target) {
                        crate::log::error(&format!("autostart toggle failed: {e}"));
                    }
                }
                CMD_TRAY_START_MIN => {
                    // v0.1.8: toggle + persist the config flag.
                    let now_on = {
                        let mut g = state_mutex.lock().unwrap();
                        g.config.start_minimized = !g.config.start_minimized;
                        if let Err(e) = save_config(&g.data_dir, &g.config) {
                            crate::log::error(&format!("start_minimized save failed: {e}"));
                        }
                        g.config.start_minimized
                    };
                    crate::log::info(&format!(
                        "start_minimized: {}",
                        if now_on { "enabled" } else { "disabled" }
                    ));
                }
                CMD_TRAY_EXIT => {
                    crate::log::info("exit requested via tray menu");
                    let taken = {
                        let mut g = state_mutex.lock().unwrap();
                        g.tray.take()
                    };
                    drop(taken); // NIM_DELETE, no lock held
                    PostQuitMessage(0);
                }
                _ => {}
            }
            0
        }
        WM_NCHITTEST => {
            // Drag by empty header space; collapse button stays clickable.
            let x = ((lparam as u32) & 0xFFFF) as i16 as f32;
            let y = (((lparam as u32) >> 16) & 0xFFFF) as i16 as f32;
            // lparam is screen coords for WM_NCHITTEST; convert approx
            // by window rect.
            let mut wr: RECT = std::mem::zeroed();
            windows_sys::Win32::UI::WindowsAndMessaging::GetWindowRect(hwnd, &mut wr);
            let cx = x - wr.left as f32;
            let cy = y - wr.top as f32;
            let mut rc: RECT = std::mem::zeroed();
            GetClientRect(hwnd, &mut rc);
            let boxes = compute_hitboxes(
                (rc.right - rc.left).max(1) as f32,
                (rc.bottom - rc.top).max(1) as f32,
            );
            let in_collapse = cx >= boxes.collapse_btn.left
                && cx <= boxes.collapse_btn.right
                && cy >= boxes.collapse_btn.top
                && cy <= boxes.collapse_btn.bottom;
            let result = if (0.0..40.0).contains(&cy) && !in_collapse {
                HTCAPTION as LRESULT
            } else {
                DefWindowProcW(hwnd, msg, wparam, lparam)
            };
            // v0.1.5 diagnostic: log the returned hit-test value for
            // the first 20 invocations only (bounded — hit tests fire
            // constantly). Shows whether clicks are being classified
            // HTCAPTION / HTTRANSPARENT instead of HTCLIENT.
            if NCHITTEST_LOG_COUNT.fetch_add(1, Ordering::SeqCst) < 20 {
                crate::log::info(&format!("nchittest: client=({cx:.0},{cy:.0}) -> {result}"));
            }
            result
        }
        WM_MOUSEACTIVATE => {
            // v0.1.5: a click explicitly activates the popup (guards
            // against any path where the first click only focuses
            // without activating, eating the interaction).
            MA_ACTIVATE as LRESULT
        }
        WM_MOUSEMOVE => {
            // v0.1.5 diagnostic: log only the first window mousemove
            // to prove mouse messages reach this window at all.
            if !FIRST_WINDOW_MOUSEMOVE.swap(true, Ordering::SeqCst) {
                crate::log::info("first window WM_MOUSEMOVE received (mouse delivery proven)");
            }
            // v0.1.7: hover tracking for visual feedback. Repaint
            // only when the hovered element actually changes.
            let x = ((lparam as u32) & 0xFFFF) as i16 as f32;
            let y = (((lparam as u32) >> 16) & 0xFFFF) as i16 as f32;
            let mut rc: RECT = std::mem::zeroed();
            GetClientRect(hwnd, &mut rc);
            let boxes = compute_hitboxes(
                (rc.right - rc.left).max(1) as f32,
                (rc.bottom - rc.top).max(1) as f32,
            );
            let hit =
                |r: &renderer::RectF| x >= r.left && x <= r.right && y >= r.top && y <= r.bottom;
            let new_hover = if hit(&boxes.collapse_btn) {
                renderer::HOVER_COLLAPSE
            } else if hit(&boxes.send_btn) {
                renderer::HOVER_SEND
            } else if hit(&boxes.input_box) {
                renderer::HOVER_INPUT
            } else {
                renderer::HOVER_NONE
            };
            let changed = {
                let mut g = state_mutex.lock().unwrap();
                let changed = g.hover != new_hover;
                g.hover = new_hover;
                changed
            };
            // (Re-)arm leave tracking; re-arming is harmless.
            unsafe {
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                TrackMouseEvent(&mut tme);
            }
            if changed {
                InvalidateRect(hwnd, null_mut(), 0);
            }
            0
        }
        WM_MOUSELEAVE_MSG => {
            // v0.1.7: pointer left the window — drop hover.
            let changed = {
                let mut g = state_mutex.lock().unwrap();
                let changed = g.hover != renderer::HOVER_NONE;
                g.hover = renderer::HOVER_NONE;
                changed
            };
            if changed {
                InvalidateRect(hwnd, null_mut(), 0);
            }
            0
        }
        WM_LBUTTONUP => {
            // v0.1.7: release the Send pressed visual.
            let was_pressed = {
                let mut g = state_mutex.lock().unwrap();
                let was = g.pressed_send;
                g.pressed_send = false;
                was
            };
            if was_pressed {
                InvalidateRect(hwnd, null_mut(), 0);
            }
            0
        }
        WM_SIZE => {
            let w = (lparam as u32) & 0xFFFF;
            let h = ((lparam as u32) >> 16) & 0xFFFF;
            if let Ok(mut g) = state_mutex.lock() {
                if let Some(r) = &mut g.renderer {
                    r.resize(w, h);
                }
            }
            0
        }
        WM_PAINT => {
            // Paint path: the renderer issues no message-dispatching
            // calls (ValidateRect only), so holding the lock here
            // cannot re-enter a locking handler.
            let mut g = state_mutex.lock().unwrap();
            if g.renderer.is_none() {
                match Renderer::new(hwnd) {
                    Ok(r) => g.renderer = Some(r),
                    Err(e) => {
                        // Fatal (popup can never paint), but WM_PAINT
                        // retries — record it only once.
                        if !RENDERER_FATAL_LOGGED.swap(true, Ordering::SeqCst) {
                            crate::log::mark_fatal(&format!(
                                "WM_PAINT: renderer unavailable, popup cannot paint: {e}"
                            ));
                        }
                    }
                }
            }
            // Clone paint inputs so the renderer can be borrowed
            // mutably without holding an immutable borrow of `g`.
            let messages = g.messages.clone();
            let input = g.input.clone();
            let sending = g.sending;
            let status = g.status_msg.clone();
            let scroll = g.scroll_offset;
            let focused = g.input_focused;
            let feedback = renderer::UiFeedback {
                hover: g.hover,
                pressed_send: g.pressed_send,
                caret_on: g.caret_on,
            };
            // v0.1.9: one log line per message-count change, so a
            // field log proves bubbles are actually being painted
            // (the v0.1.8 blank-window bug painted zero, silently).
            if g.messages.len() != g.last_painted_count {
                crate::log::info(&format!("paint: drawing {} message(s)", g.messages.len()));
                g.last_painted_count = g.messages.len();
            }
            if let Some(r) = &mut g.renderer {
                r.paint(
                    hwnd,
                    &messages,
                    &input,
                    sending,
                    status.as_deref(),
                    scroll,
                    focused,
                    feedback,
                );
            }
            0
        }
        WM_LBUTTONDOWN => {
            let x = ((lparam as u32) & 0xFFFF) as i16 as f32;
            let y = (((lparam as u32) >> 16) & 0xFFFF) as i16 as f32;
            let mut rc: RECT = std::mem::zeroed();
            GetClientRect(hwnd, &mut rc);
            let client_w = (rc.right - rc.left).max(1);
            let client_h = (rc.bottom - rc.top).max(1);
            let boxes = compute_hitboxes(client_w as f32, client_h as f32);
            let hit =
                |r: &renderer::RectF| x >= r.left && x <= r.right && y >= r.top && y <= r.bottom;
            // v0.1.5 diagnostic: log every click + verdict BEFORE
            // acting, so the field log shows whether clicks arrive
            // and what they hit. Coords + verdict only, no content.
            let verdict = if hit(&boxes.collapse_btn) {
                "collapse"
            } else if hit(&boxes.send_btn) {
                "send"
            } else if hit(&boxes.input_box) {
                "input"
            } else {
                "no hitbox"
            };
            crate::log::info(&format!(
                "click: ({x:.0},{y:.0}) client={client_w}x{client_h} -> {verdict}"
            ));
            if verdict == "collapse" {
                do_hide(state_mutex, hwnd, "collapse button");
                return 0;
            }
            // v0.1.6: every non-collapse click explicitly grabs
            // keyboard focus BEFORE acting. The v0.1.5 field log
            // proved mouse delivery works but no WM_KEYDOWN/WM_CHAR
            // ever arrived, so do not rely on show-time focus
            // surviving to the click. No state lock is held across
            // these calls (SetFocus synchronously delivers
            // WM_SETFOCUS, whose handler locks the state).
            let (before_fg, before_focus, after_fg, after_focus) = unsafe {
                let before_fg = GetForegroundWindow() == hwnd;
                let before_focus = GetFocus() == hwnd;
                SetForegroundWindow(hwnd);
                SetFocus(hwnd);
                (
                    before_fg,
                    before_focus,
                    GetForegroundWindow() == hwnd,
                    GetFocus() == hwnd,
                )
            };
            {
                let mut g = state_mutex.lock().unwrap();
                g.input_focused = true;
                // v0.1.7: Send pressed visual until LBUTTONUP.
                if verdict == "send" {
                    g.pressed_send = true;
                }
            }
            crate::log::info(&format!(
                "click focus grab: before_fg={before_fg} before_focus={before_focus} after_fg={after_fg} after_focus={after_focus}"
            ));
            if verdict == "send" {
                submit_current_input(hwnd, state_mutex);
                return 0;
            }
            if verdict == "input" {
                InvalidateRect(hwnd, null_mut(), 0);
            }
            0
        }
        WM_MOUSEWHEEL => {
            let delta = (((wparam >> 16) as u16) as i16) as f32 / (WHEEL_DELTA as f32);
            {
                let mut g = state_mutex.lock().unwrap();
                // v0.1.9: from the scroll-to-bottom sentinel (1e6)
                // any wheel step stayed >= 1e5 and paint stayed
                // bottom-anchored, so wheel scrolling after a send
                // was dead. Convert the sentinel to the effective
                // scroll (the overflow amount) first, then apply
                // the delta clamped to that same maximum.
                let mut rc: RECT = std::mem::zeroed();
                GetClientRect(hwnd, &mut rc);
                let boxes = compute_hitboxes(
                    (rc.right - rc.left).max(1) as f32,
                    (rc.bottom - rc.top).max(1) as f32,
                );
                // v0.2.0: scroll math uses the SAME DirectWrite
                // measurement as paint (Renderer::content_height),
                // so bounds cannot drift from rendered heights.
                // The renderer may not exist yet on a very early
                // wheel event — only then use the old estimate.
                let chat_w = boxes.chat_area.right - boxes.chat_area.left;
                let total = match &g.renderer {
                    Some(r) => r.content_height(&g.messages, chat_w),
                    None => renderer::estimate_content_height(&g.messages),
                };
                let view_h = boxes.chat_area.bottom - boxes.chat_area.top - 12.0;
                let max_scroll = (total - view_h).max(0.0);
                if g.scroll_offset >= 1e5 {
                    g.scroll_offset = max_scroll;
                }
                g.scroll_offset = (g.scroll_offset - delta * 36.0).clamp(0.0, max_scroll);
            }
            InvalidateRect(hwnd, null_mut(), 0);
            0
        }
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            let vk = wparam as u32;
            // v0.1.5 diagnostic: every keydown, vk code only.
            crate::log::info(&format!("keydown vk=0x{vk:02X}"));
            let ctrl = (GetKeyState(VK_CONTROL as i32) as u16) & 0x8000 != 0;
            let shift = (GetKeyState(VK_SHIFT as i32) as u16) & 0x8000 != 0;
            if vk == VK_ESCAPE as u32 {
                do_hide(state_mutex, hwnd, "Esc");
                return 0;
            }
            if ctrl && vk == b'L' as u32 {
                clear_conversation(hwnd, state_mutex);
                return 0;
            }
            if vk == VK_RETURN as u32 {
                if shift {
                    {
                        let mut g = state_mutex.lock().unwrap();
                        g.input.push('\n');
                    }
                    InvalidateRect(hwnd, null_mut(), 0);
                } else {
                    submit_current_input(hwnd, state_mutex);
                }
                return 0;
            }
            if vk == VK_BACK as u32 {
                {
                    let mut g = state_mutex.lock().unwrap();
                    g.input.pop();
                }
                InvalidateRect(hwnd, null_mut(), 0);
                return 0;
            }
            0
        }
        WM_CHAR => {
            let ch_u32 = wparam as u32;
            // v0.1.5 diagnostic: log the CODEPOINT only (accepted or
            // rejected). The composed input string is never logged —
            // chat content stays out of run.log.
            // Return arrives as WM_CHAR 13 too; Enter is handled in
            // WM_KEYDOWN, so skip CR/LF here to avoid double-send.
            if ch_u32 >= 0x20 && ch_u32 != 0x7F {
                if let Some(ch) = char::from_u32(ch_u32) {
                    crate::log::info(&format!("char accepted: 0x{ch_u32:04X} '{ch}'"));
                    {
                        let mut g = state_mutex.lock().unwrap();
                        g.input.push(ch);
                    }
                    InvalidateRect(hwnd, null_mut(), 0);
                } else {
                    crate::log::info(&format!("char rejected: 0x{ch_u32:04X} (invalid)"));
                }
            } else {
                crate::log::info(&format!("char rejected: 0x{ch_u32:04X} (control)"));
            }
            0
        }
        WM_SETFOCUS => {
            {
                let mut g = state_mutex.lock().unwrap();
                g.input_focused = true;
                // v0.1.7: caret starts a blink cycle in the on phase.
                g.caret_on = true;
                // v0.2.0: focus is back — any pending focus-loss
                // suppression has served its purpose.
                g.suppress_focus_hide = false;
            }
            crate::log::info("focus set");
            KillTimer(hwnd, TIMER_HIDE_DEBOUNCE);
            InvalidateRect(hwnd, null_mut(), 0);
            0
        }
        WM_KILLFOCUS => {
            let (hide_on_blur, suppressed) = {
                let mut g = state_mutex.lock().unwrap();
                g.input_focused = false;
                // v0.1.7: hover feedback ends with focus.
                g.hover = renderer::HOVER_NONE;
                g.pressed_send = false;
                // v0.2.0: focus loss caused by OUR tray menu or an
                // external editor we just opened is expected — do
                // not start the hide debounce for it. The one-shot
                // suppress flag is consumed here; menu_open clears
                // when the menu closes.
                let suppressed = g.suppress_focus_hide || g.menu_open;
                g.suppress_focus_hide = false;
                (g.config.hide_on_focus_loss, suppressed)
            };
            crate::log::info(&format!(
                "focus killed (hide_on_focus_loss={hide_on_blur} suppressed={suppressed})"
            ));
            InvalidateRect(hwnd, null_mut(), 0);
            if hide_on_blur && !suppressed {
                SetTimer(hwnd, TIMER_HIDE_DEBOUNCE, 120, None);
            }
            0
        }
        WM_TIMER => {
            if wparam == TIMER_HIDE_DEBOUNCE {
                KillTimer(hwnd, TIMER_HIDE_DEBOUNCE);
                let (focused, suppressed) = {
                    let mut g = state_mutex.lock().unwrap();
                    // v0.2.0: a suppression raised after this timer
                    // was armed (menu opened / editor launched in the
                    // meantime) cancels the pending hide too.
                    let suppressed = g.suppress_focus_hide || g.menu_open;
                    g.suppress_focus_hide = false;
                    (g.input_focused, suppressed)
                };
                if IsWindowVisible(hwnd) != 0 && !focused && !suppressed {
                    do_hide(state_mutex, hwnd, "focus-loss timer");
                }
            } else if wparam == TIMER_CARET {
                // v0.1.7: blink the caret while visible + focused.
                let toggled = {
                    let mut g = state_mutex.lock().unwrap();
                    if IsWindowVisible(hwnd) != 0 && g.input_focused {
                        g.caret_on = !g.caret_on;
                        true
                    } else {
                        false
                    }
                };
                if toggled {
                    InvalidateRect(hwnd, null_mut(), 0);
                }
            }
            0
        }
        WM_CHAT_REPLY => {
            let reply_ptr = lparam as *mut String;
            let reply = if !reply_ptr.is_null() {
                *Box::from_raw(reply_ptr)
            } else {
                String::new()
            };
            // v0.2.0: stale-id guard. The payload is already freed
            // (from_raw above) either way. A reply whose request was
            // superseded (Clear Chat / a newer submit) must NOT
            // append to the current conversation — but the request
            // HAS finished, so clear `sending` (submit is gated on
            // !sending, so it can only belong to this stale request).
            let req_id = wparam as u64;
            let stale = {
                let mut g = state_mutex.lock().unwrap();
                if req_id != g.request_id {
                    g.sending = false;
                    true
                } else {
                    false
                }
            };
            if stale {
                crate::log::info("chat reply ignored (stale id)");
                update_tray_tooltip(state_mutex, "ChatJimmy AI");
                InvalidateRect(hwnd, null_mut(), 0);
                return 0;
            }
            crate::log::info(&format!(
                "chat reply delivered to UI: len={}",
                reply.chars().count()
            ));
            {
                let mut g = state_mutex.lock().unwrap();
                g.sending = false;
                if !reply.is_empty() {
                    g.messages.push(ChatMessage {
                        role: "assistant".to_string(),
                        content: reply,
                    });
                    g.persist_if_enabled();
                    g.scroll_offset = 1e6;
                }
            }
            update_tray_tooltip(state_mutex, "ChatJimmy AI");
            InvalidateRect(hwnd, null_mut(), 0);
            0
        }
        WM_CHAT_ERROR => {
            let err_ptr = lparam as *mut ChatErrorMsg;
            let msg_in = if !err_ptr.is_null() {
                *Box::from_raw(err_ptr)
            } else {
                ChatErrorMsg {
                    draft: String::new(),
                    error: "Unknown request error".to_string(),
                }
            };
            // v0.2.0: stale-id guard (payload freed above either
            // way). A superseded request's error must not restore
            // its draft or flag the current conversation.
            let req_id = wparam as u64;
            let stale = {
                let mut g = state_mutex.lock().unwrap();
                if req_id != g.request_id {
                    g.sending = false;
                    true
                } else {
                    false
                }
            };
            if stale {
                crate::log::info("chat error ignored (stale id)");
                update_tray_tooltip(state_mutex, "ChatJimmy AI");
                InvalidateRect(hwnd, null_mut(), 0);
                return 0;
            }
            // Log ONLY the error text (never the draft content).
            crate::log::error(&format!(
                "chat error delivered to UI: {:.200}",
                msg_in.error
            ));
            {
                let mut g = state_mutex.lock().unwrap();
                g.sending = false;
                // Restore the failed draft and drop the optimistic
                // user bubble (its text is back in the box). If the
                // user typed something new while waiting, the draft
                // is PREPENDED to it — never silently discarded.
                if !msg_in.draft.trim().is_empty() {
                    if g.input.is_empty() {
                        g.input = msg_in.draft.clone();
                    } else {
                        g.input = format!("{}\n{}", msg_in.draft, g.input);
                    }
                    if let Some(last) = g.messages.last() {
                        if last.role == "user" && last.content == msg_in.draft.trim() {
                            g.messages.pop();
                            g.persist_if_enabled();
                        }
                    }
                }
                g.status_msg = Some(msg_in.error.clone());
            }
            update_tray_tooltip(state_mutex, "ChatJimmy AI");
            InvalidateRect(hwnd, null_mut(), 0);
            0
        }
        WM_DPICHANGED => {
            // v0.2.0: the window moved to a monitor with a different
            // DPI. Apply the system-suggested rect from lparam (no
            // lock held across SetWindowPos), then drop the render
            // target so the next paint recreates it at the new size.
            let suggested = lparam as *const RECT;
            if !suggested.is_null() {
                let r = unsafe { *suggested };
                crate::log::info(&format!(
                    "dpi changed: applying suggested rect {}x{} at ({},{})",
                    r.right - r.left,
                    r.bottom - r.top,
                    r.left,
                    r.top
                ));
                unsafe {
                    SetWindowPos(
                        hwnd,
                        null_mut(),
                        r.left,
                        r.top,
                        r.right - r.left,
                        r.bottom - r.top,
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
            }
            if let Ok(mut g) = state_mutex.lock() {
                if let Some(r) = &mut g.renderer {
                    r.resize(0, 0);
                }
            }
            InvalidateRect(hwnd, null_mut(), 0);
            0
        }
        WM_CLOSE => {
            do_hide(state_mutex, hwnd, "WM_CLOSE");
            0
        }
        WM_DESTROY => {
            crate::log::info("WM_DESTROY: shutting down");
            let (taken_tray, taken_renderer) = {
                let mut g = state_mutex.lock().unwrap();
                (g.tray.take(), g.renderer.take())
            };
            drop(taken_tray);
            drop(taken_renderer);
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn ensure_single_instance() -> bool {
    let name: Vec<u16> = "Global\\ChatJimmyTray_SingleInstance_v1\0"
        .encode_utf16()
        .collect();
    let handle = unsafe { CreateMutexW(null_mut(), 1, name.as_ptr()) };
    if handle.is_null() {
        crate::log::warn("single-instance mutex creation failed; continuing");
        return true;
    }
    let last_err = unsafe { GetLastError() };
    last_err != 183 // ERROR_ALREADY_EXISTS
}

pub fn run() {
    let dir = data_dir();
    crate::log::init(&dir);
    // CLI flags first (--help / --clean / --set-* / --headless):
    // handled in cli.rs. Handled means exit/return before any GUI
    // work — the settings flags in particular run BEFORE the crash
    // handlers and the single-instance mutex, because they only touch
    // the registry + config file and the NSIS installer invokes them
    // while another instance may be running.
    let args: Vec<String> = std::env::args().collect();
    if crate::cli::process_early_args(&args) == crate::cli::EarlyArgs::Handled {
        return;
    }
    // GUI mode from here on: arm the crash exit handler (panic hook +
    // SEH filter). The CLI paths above never reach this, so they can
    // never pop open an editor.
    install_crash_handlers();
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    if !ensure_single_instance() {
        crate::log::warn("single-instance: another instance is already running; exiting");
        return;
    }
    crate::log::info("single-instance: primary instance");
    let state = Arc::new(Mutex::new(AppState::new()));
    {
        let g = state.lock().unwrap();
        crate::log::info(&format!(
            "startup: ChatJimmy Tray v{} exe={} data_dir={} endpoint={} model={} top_k={} save_history={} hide_on_focus_loss={} popup={}x{} log={}",
            VERSION,
            std::env::current_exe()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|_| "<unknown>".to_string()),
            g.data_dir.display(),
            g.config.endpoint,
            g.config.model,
            g.config.top_k,
            g.config.save_history,
            g.config.hide_on_focus_loss,
            g.config.popup_width,
            g.config.popup_height,
            crate::log::log_path(&g.data_dir).display(),
        ));
    }
    let hinstance = unsafe { GetModuleHandleW(null_mut()) };
    let class_name: Vec<u16> = "ChatJimmyTrayPopupClass\0".encode_utf16().collect();
    let win_title: Vec<u16> = "ChatJimmy AI\0".encode_utf16().collect();
    // Embedded app icon (assets/icon.ico via winres, resource id 1).
    // (MAKEINTRESOURCEW(IDI_APP) spelled out: an integer resource name
    // is just the id cast to a PCWSTR pointer.)
    let app_icon = unsafe { LoadIconW(hinstance, IDI_APP as usize as *const u16) };
    if app_icon.is_null() {
        crate::log::warn("app icon resource not found; continuing without it");
    } else {
        crate::log::info("app icon loaded from embedded resource");
    }
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: 0,
        lpfnWndProc: Some(wnd_proc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: hinstance,
        hIcon: app_icon,
        // Class cursor must be the arrow: null leaves the launch
        // busy cursor stuck on the window (field report v0.1.9).
        hCursor: unsafe { LoadCursorW(null_mut(), IDC_ARROW) },
        hbrBackground: null_mut(),
        lpszMenuName: null_mut(),
        lpszClassName: class_name.as_ptr(),
        hIconSm: app_icon,
    };
    unsafe { RegisterClassExW(&wc) };
    let (w, h) = {
        let g = state.lock().unwrap();
        (g.config.popup_width, g.config.popup_height)
    };
    let arc_raw = Arc::into_raw(Arc::clone(&state));
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            class_name.as_ptr(),
            win_title.as_ptr(),
            WS_POPUP,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            w,
            h,
            null_mut(),
            null_mut(),
            hinstance,
            arc_raw as *const std::ffi::c_void,
        )
    };
    if hwnd.is_null() {
        crate::log::mark_fatal(&format!(
            "window creation failed: GetLastError={}",
            unsafe { GetLastError() }
        ));
        unsafe {
            let _ = Arc::from_raw(arc_raw);
        }
        return;
    }
    crate::log::info("window created");
    let taskbar_msg = unsafe {
        let s: Vec<u16> = "TaskbarCreated\0".encode_utf16().collect();
        RegisterWindowMessageW(s.as_ptr())
    };
    {
        let mut g = state.lock().unwrap();
        g.taskbar_created_msg = taskbar_msg;
    }
    // Create the tray icon WITHOUT the lock held (Shell_NotifyIconW),
    // then store it.
    match TrayIcon::new(hwnd, 1) {
        Ok(tray) => {
            crate::log::info("tray NIM_ADD: ok");
            let mut g = state.lock().unwrap();
            g.tray = Some(tray);
        }
        Err(e) => crate::log::mark_fatal(&format!("tray NIM_ADD failed: {e}")),
    }
    // v0.1.8: start_minimized — stay in the tray at launch.
    let start_minimized = {
        let g = state.lock().unwrap();
        g.config.start_minimized
    };
    if start_minimized {
        crate::log::info("startup: start_minimized=true, staying in tray");
    } else {
        do_show(&state, hwnd, "launch");
    }
    let mut msg: MSG = unsafe { std::mem::zeroed() };
    unsafe {
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        let _ = Arc::from_raw(arc_raw);
    }
    if crate::log::is_fatal() {
        crate::log::error("exiting after a fatal error");
        crate::log::open_log_in_editor();
    } else {
        crate::log::info("clean exit");
    }
}
