#![cfg_attr(windows, windows_subsystem = "windows")]

mod client;
mod config;
mod log;
#[cfg(windows)]
mod renderer;
#[cfg(windows)]
mod tray;

use client::{send_chat, ChatMessage};
use config::{clean_local_data, data_dir, load_or_create_config};

const VERSION: &str = env!("CARGO_PKG_VERSION");

fn help_text() -> String {
    format!(
        "ChatJimmy Tray v{VERSION}\n\
         Usage:\n  \
           chatjimmy-tray.exe                     Run tray popup client\n  \
           chatjimmy-tray.exe --headless \"...\"    Send single prompt via CLI\n  \
           chatjimmy-tray.exe --clean             Remove local data/ directory\n\
         Log file (local only, no telemetry): {}",
        log::log_path(&data_dir()).display()
    )
}

#[cfg(not(windows))]
fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("{}", help_text());
        return;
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

fn run_headless_prompt(prompt: &str) -> i32 {
    let dir = data_dir();
    log::init(&dir);
    let cfg = load_or_create_config(&dir);
    log::info(&format!(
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
            log::info(&format!("headless reply: len={}", reply.chars().count()));
            println!("{reply}");
            0
        }
        Err(err) => {
            log::error(&format!("headless error: {err}"));
            eprintln!("{err}");
            1
        }
    }
}

#[cfg(windows)]
mod win {
    use super::*;
    use config::{load_history, save_history, AppConfig};
    use renderer::{compute_hitboxes, Renderer};
    use std::path::{Path, PathBuf};
    use std::ptr::null_mut;
    use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use tray::{
        is_tray_click_toggle, is_tray_right_click, TrayIcon, CMD_TRAY_CLEAR, CMD_TRAY_CONFIG,
        CMD_TRAY_EXIT, CMD_TRAY_LOG, CMD_TRAY_TOGGLE, WM_TRAYICON,
    };
    use windows_sys::Win32::Foundation::{
        GetLastError, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
    };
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
        GetFocus, GetKeyState, GetKeyboardLayout, GetKeyboardState, SetFocus, ToUnicodeEx,
        TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_BACK, VK_CONTROL, VK_ESCAPE, VK_MENU,
        VK_RETURN, VK_SHIFT,
    };
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, CreateWindowExW, DefWindowProcW, DispatchMessageW, GetClientRect,
        GetCursorPos, GetForegroundWindow, GetMessageW, GetWindowLongPtrW, IsWindowVisible,
        KillTimer, LoadIconW, PostMessageW, PostQuitMessage, RegisterClassExW,
        RegisterWindowMessageW, SetForegroundWindow, SetTimer, SetWindowLongPtrW, SetWindowPos,
        SetWindowsHookExW, ShowWindow, TranslateMessage, UnhookWindowsHookEx, CREATESTRUCTW,
        CW_USEDEFAULT, GWLP_USERDATA, HHOOK, HTCAPTION, HWND_TOPMOST, MA_ACTIVATE, MSG,
        SWP_NOACTIVATE, SW_HIDE, SW_SHOW, WHEEL_DELTA, WH_KEYBOARD_LL, WM_APP, WM_CHAR, WM_CLOSE,
        WM_COMMAND, WM_CREATE, WM_DESTROY, WM_KEYDOWN, WM_KILLFOCUS, WM_LBUTTONDOWN, WM_LBUTTONUP,
        WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCHITTEST, WM_PAINT, WM_SETFOCUS,
        WM_SIZE, WM_SYSKEYDOWN, WM_TIMER, WNDCLASSEXW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
    };

    pub const WM_CHAT_REPLY: u32 = 0x0400 + 101;
    pub const WM_CHAT_ERROR: u32 = 0x0400 + 102;
    /// v0.1.7: posted by the WH_KEYBOARD_LL hook proc when a key is
    /// pressed while the popup owns the foreground (see ll_keyboard_proc).
    pub const WM_LLKEY: u32 = WM_APP + 0x42;
    const TIMER_HIDE_DEBOUNCE: usize = 1;
    const TIMER_CARET: usize = 2;
    /// WM_MOUSELEAVE (0x02A3). The named const lives under the
    /// Win32_UI_Controls feature in windows-sys 0.59, which this crate
    /// does not enable; spelled out to avoid a feature addition for a
    /// single message id.
    const WM_MOUSELEAVE_MSG: u32 = 0x02A3;
    /// Popup HWND for the LL keyboard hook (0 = none). The hook proc is
    /// a bare extern fn with no captures, so it reads the target hwnd
    /// from here.
    static HOOK_HWND: AtomicUsize = AtomicUsize::new(0);
    /// Installed WH_KEYBOARD_LL handle (0 = not installed), for a
    /// best-effort UnhookWindowsHookEx before exit.
    static LL_HOOK: AtomicUsize = AtomicUsize::new(0);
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

    /// KBDLLHOOKSTRUCT as passed to a WH_KEYBOARD_LL proc in lparam
    /// (defined locally; windows-sys exposes the name but a local layout
    /// keeps the hook self-contained).
    #[repr(C)]
    struct KbdLlHookStruct {
        vk_code: u32,
        scan_code: u32,
        flags: u32,
        time: u32,
        extra_info: usize,
    }

    /// WH_KEYBOARD_LL proc (v0.1.7). Field logs (v0.1.5/v0.1.6) proved
    /// keystrokes can fail to reach the popup's message queue while the
    /// popup provably holds foreground + keyboard focus, so this hook
    /// observes physical key presses at the lowest level and posts them
    /// to the popup as WM_LLKEY; the WM_LLKEY handler dedupes against
    /// real WM_KEYDOWN deliveries and synthesizes input only when the
    /// normal path demonstrably did not fire.
    ///
    /// LL hooks must return fast: no logging, no file IO, no locks —
    /// just the foreground/visibility gate and a PostMessageW.
    unsafe extern "system" fn ll_keyboard_proc(
        code: i32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if code >= 0 && (wparam as u32 == WM_KEYDOWN || wparam as u32 == WM_SYSKEYDOWN) {
            let hwnd_raw = HOOK_HWND.load(Ordering::SeqCst);
            if hwnd_raw != 0 {
                let hwnd = hwnd_raw as HWND;
                if GetForegroundWindow() == hwnd && IsWindowVisible(hwnd) != 0 {
                    let kb = &*(lparam as *const KbdLlHookStruct);
                    // Pack scanCode in the low bits and LLKHF_EXTENDED
                    // (flags bit 0) at bit 24 of lparam.
                    let packed = kb.scan_code | ((kb.flags & 0x01) << 24);
                    PostMessageW(hwnd, WM_LLKEY, kb.vk_code as WPARAM, packed as LPARAM);
                }
            }
        }
        CallNextHookEx(null_mut(), code, wparam, lparam)
    }

    /// Install the LL keyboard hook for the popup. GUI only — called
    /// from `run()` after window creation.
    fn install_ll_keyboard_hook(hwnd: HWND) {
        HOOK_HWND.store(hwnd as usize, Ordering::SeqCst);
        let hook = unsafe {
            SetWindowsHookExW(
                WH_KEYBOARD_LL,
                Some(ll_keyboard_proc),
                GetModuleHandleW(null_mut()),
                0,
            )
        };
        if hook.is_null() {
            crate::log::error(&format!("llhook: install FAILED GetLastError={}", unsafe {
                GetLastError()
            }));
        } else {
            LL_HOOK.store(hook as usize, Ordering::SeqCst);
            crate::log::info("llhook: installed ok");
        }
    }

    /// Best-effort unhook before exit.
    fn uninstall_ll_keyboard_hook() {
        let hook_raw = LL_HOOK.swap(0, Ordering::SeqCst);
        if hook_raw != 0 {
            unsafe { UnhookWindowsHookEx(hook_raw as HHOOK) };
        }
        HOOK_HWND.store(0, Ordering::SeqCst);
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
        /// v0.1.7 LL-hook dedupe: (vk, when) of the most recent real
        /// WM_KEYDOWN the normal path delivered.
        last_real_key: Option<(u32, std::time::Instant)>,
        /// v0.1.7 pointer feedback: hovered element (renderer::HOVER_*).
        hover: u8,
        /// v0.1.7: Send is visually pressed between LBUTTONDOWN/UP.
        pressed_send: bool,
        /// v0.1.7: caret blink phase (TIMER_CARET toggles while focused).
        caret_on: bool,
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
                last_real_key: None,
                hover: renderer::HOVER_NONE,
                pressed_send: false,
                caret_on: true,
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
                    Some(Pending {
                        endpoint: g.config.endpoint.clone(),
                        model: g.config.model.clone(),
                        sys_prompt: g.config.system_prompt.clone(),
                        top_k: g.config.top_k,
                        snapshot: g.messages.clone(),
                        draft,
                        prompt_len: text.chars().count(),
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
                            0,
                            Box::into_raw(boxed) as LPARAM,
                        );
                    }
                }
                Err(err) => {
                    crate::log::error(&format!("chat error: {err}"));
                    // Pack draft + error so UI can restore the draft.
                    let boxed = Box::new(format!("{}\u{1}\u{1}{err}", p.draft));
                    unsafe {
                        PostMessageW(
                            target_hwnd,
                            WM_CHAT_ERROR,
                            0,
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
            g.messages.clear();
            g.status_msg = None;
            g.scroll_offset = 0.0;
            g.persist_if_enabled();
        }
        crate::log::info("conversation cleared");
        unsafe { InvalidateRect(hwnd, null_mut(), 0) };
    }

    /// v0.1.7 fallback input path for WM_LLKEY: replicates the
    /// WM_KEYDOWN effects for a key the LL hook saw but the normal
    /// message path never delivered. Exists because field logs proved
    /// keystrokes can fail to reach the queue while the popup holds
    /// focus; the WM_LLKEY handler's 120 ms dedupe against real
    /// WM_KEYDOWN deliveries prevents double input when the normal
    /// path works.
    fn apply_llkey_fallback(hwnd: HWND, state_mutex: &Mutex<AppState>, vk: u32, scan_code: u32) {
        if vk == VK_ESCAPE as u32 {
            do_hide(state_mutex, hwnd, "Esc (llkey fallback)");
            return;
        }
        let ctrl = (unsafe { GetKeyState(VK_CONTROL as i32) } as u16) & 0x8000 != 0;
        let shift = (unsafe { GetKeyState(VK_SHIFT as i32) } as u16) & 0x8000 != 0;
        if ctrl && vk == b'L' as u32 {
            clear_conversation(hwnd, state_mutex);
            return;
        }
        if vk == VK_RETURN as u32 {
            if shift {
                {
                    let mut g = state_mutex.lock().unwrap();
                    g.input.push('\n');
                }
                unsafe { InvalidateRect(hwnd, null_mut(), 0) };
            } else {
                submit_current_input(hwnd, state_mutex);
            }
            return;
        }
        if vk == VK_BACK as u32 {
            {
                let mut g = state_mutex.lock().unwrap();
                g.input.pop();
            }
            unsafe { InvalidateRect(hwnd, null_mut(), 0) };
            return;
        }
        // Translate the vk to character(s) with the current layout.
        let produced: Vec<char> = unsafe {
            let mut kb_state = [0u8; 256];
            GetKeyboardState(kb_state.as_mut_ptr());
            // The thread's keyboard state can lag the physical state in
            // a hook-driven path; patch the modifiers from GetKeyState.
            for k in [VK_SHIFT, VK_CONTROL, VK_MENU] {
                if (GetKeyState(k as i32) as u16) & 0x8000 != 0 {
                    kb_state[k as usize] |= 0x80;
                }
            }
            let mut buf = [0u16; 8];
            let n = ToUnicodeEx(
                vk,
                scan_code,
                kb_state.as_ptr(),
                buf.as_mut_ptr(),
                buf.len() as i32,
                0,
                GetKeyboardLayout(0),
            );
            if n > 0 {
                buf[..n as usize]
                    .iter()
                    .filter_map(|&u| char::from_u32(u as u32))
                    .collect()
            } else {
                Vec::new()
            }
        };
        if produced.is_empty() {
            crate::log::info(&format!("llkey fallback: no char for vk=0x{vk:02X}"));
            return;
        }
        {
            let mut g = state_mutex.lock().unwrap();
            for ch in &produced {
                if *ch >= ' ' {
                    crate::log::info(&format!("llkey fallback: char 0x{:04X}", *ch as u32));
                    g.input.push(*ch);
                }
            }
        }
        unsafe { InvalidateRect(hwnd, null_mut(), 0) };
    }

    /// ShellExecuteW "open" — must be called WITHOUT the state lock held.
    fn shell_open(path: &Path) {
        let file_w: Vec<u16> = path
            .to_string_lossy()
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let op_w: Vec<u16> = "open\0".encode_utf16().collect();
        unsafe {
            ShellExecuteW(
                null_mut(),
                op_w.as_ptr(),
                file_w.as_ptr(),
                null_mut(),
                null_mut(),
                1,
            );
        }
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
                        g.tray.take()
                    };
                    if let Some(tray) = taken {
                        tray.show_context_menu();
                        let mut g = state_mutex.lock().unwrap();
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
                            let g = state_mutex.lock().unwrap();
                            g.data_dir.clone()
                        };
                        let _ = load_or_create_config(&dir);
                        shell_open(&config::config_path(&dir));
                    }
                    CMD_TRAY_LOG => {
                        let dir = {
                            let g = state_mutex.lock().unwrap();
                            g.data_dir.clone()
                        };
                        shell_open(&crate::log::log_path(&dir));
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
                let hit = |r: &renderer::RectF| {
                    x >= r.left && x <= r.right && y >= r.top && y <= r.bottom
                };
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
                let hit = |r: &renderer::RectF| {
                    x >= r.left && x <= r.right && y >= r.top && y <= r.bottom
                };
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
                    g.scroll_offset = (g.scroll_offset - delta * 36.0).clamp(0.0, 1e6);
                }
                InvalidateRect(hwnd, null_mut(), 0);
                0
            }
            WM_KEYDOWN => {
                let vk = wparam as u32;
                // v0.1.5 diagnostic: every keydown, vk code only.
                crate::log::info(&format!("keydown vk=0x{vk:02X}"));
                // v0.1.7: record for the WM_LLKEY dedupe — proof the
                // normal path delivered this key.
                {
                    let mut g = state_mutex.lock().unwrap();
                    g.last_real_key = Some((vk, std::time::Instant::now()));
                }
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
            WM_LLKEY => {
                // v0.1.7: a physical key press observed by the LL hook
                // while the popup held the foreground. If the normal
                // path delivered the same vk within the last 120 ms it
                // already handled the key — do nothing. Otherwise the
                // keystroke never reached this queue (the field-proven
                // failure), so synthesize its effect here.
                let vk = wparam as u32;
                let packed = lparam as u32;
                let scan_code = packed & 0xFF;
                let extended = ((packed >> 24) & 0x01) != 0;
                let recent = {
                    let g = state_mutex.lock().unwrap();
                    matches!(g.last_real_key, Some((k, t)) if k == vk
                        && t.elapsed() <= std::time::Duration::from_millis(120))
                };
                crate::log::info(&format!(
                    "llkey: vk=0x{vk:02X} extended={extended} real_keydown_recent={recent}"
                ));
                if !recent {
                    crate::log::info(&format!("llkey fallback: synthesizing vk=0x{vk:02X}"));
                    apply_llkey_fallback(hwnd, state_mutex, vk, scan_code);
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
                }
                crate::log::info("focus set");
                KillTimer(hwnd, TIMER_HIDE_DEBOUNCE);
                InvalidateRect(hwnd, null_mut(), 0);
                0
            }
            WM_KILLFOCUS => {
                let hide_on_blur = {
                    let mut g = state_mutex.lock().unwrap();
                    g.input_focused = false;
                    // v0.1.7: hover feedback ends with focus.
                    g.hover = renderer::HOVER_NONE;
                    g.pressed_send = false;
                    g.config.hide_on_focus_loss
                };
                crate::log::info(&format!("focus killed (hide_on_focus_loss={hide_on_blur})"));
                InvalidateRect(hwnd, null_mut(), 0);
                if hide_on_blur {
                    SetTimer(hwnd, TIMER_HIDE_DEBOUNCE, 120, None);
                }
                0
            }
            WM_TIMER => {
                if wparam == TIMER_HIDE_DEBOUNCE {
                    KillTimer(hwnd, TIMER_HIDE_DEBOUNCE);
                    let focused = {
                        let g = state_mutex.lock().unwrap();
                        g.input_focused
                    };
                    if IsWindowVisible(hwnd) != 0 && !focused {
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
                let err_ptr = lparam as *mut String;
                let packed = if !err_ptr.is_null() {
                    *Box::from_raw(err_ptr)
                } else {
                    "Unknown request error".to_string()
                };
                // Log ONLY the error text (never the packed draft content).
                let err_for_log = packed
                    .split_once("\u{1}\u{1}")
                    .map(|(_, e)| e)
                    .unwrap_or(&packed);
                crate::log::error(&format!("chat error delivered to UI: {:.200}", err_for_log));
                {
                    let mut g = state_mutex.lock().unwrap();
                    g.sending = false;
                    // Restore draft (packed as draft \x01\x01 error) and drop
                    // the optimistic user bubble if the draft is restored.
                    if let Some((draft, err)) = packed.split_once("\u{1}\u{1}") {
                        if g.input.is_empty() && !draft.trim().is_empty() {
                            g.input = draft.to_string();
                            // Remove the failed user message so resend does not duplicate it.
                            if let Some(last) = g.messages.last() {
                                if last.role == "user" && last.content == draft.trim() {
                                    g.messages.pop();
                                    g.persist_if_enabled();
                                }
                            }
                        }
                        g.status_msg = Some(err.to_string());
                    } else {
                        g.status_msg = Some(packed);
                    }
                }
                update_tray_tooltip(state_mutex, "ChatJimmy AI");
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
        let args: Vec<String> = std::env::args().collect();
        if args.iter().any(|a| a == "--help" || a == "-h") {
            println!("{}", help_text());
            return;
        }
        if args.iter().any(|a| a == "--clean" || a == "--uninstall") {
            crate::log::info("clean requested: removing local data directory");
            let _ = clean_local_data(&data_dir());
            return;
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
            std::process::exit(super::run_headless_prompt(prompt.trim()));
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
            hCursor: null_mut(),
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
        // v0.1.7: LL keyboard hook — diagnostic + fallback input for
        // keystrokes that never reach this queue (see ll_keyboard_proc).
        install_ll_keyboard_hook(hwnd);
        do_show(&state, hwnd, "launch");
        let mut msg: MSG = unsafe { std::mem::zeroed() };
        unsafe {
            while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            let _ = Arc::from_raw(arc_raw);
        }
        uninstall_ll_keyboard_hook();
        if crate::log::is_fatal() {
            crate::log::error("exiting after a fatal error");
            crate::log::open_log_in_editor();
        } else {
            crate::log::info("clean exit");
        }
    }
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
    });
    if needs_console {
        unsafe {
            windows_sys::Win32::System::Console::AttachConsole(u32::MAX);
        }
    }
    win::run();
    // Covers fatal early returns from run() that never reached the
    // message loop (e.g. window creation failure). Once-guarded, and
    // FATAL is only ever set on the GUI path, so CLI runs skip this.
    if log::is_fatal() {
        log::open_log_in_editor();
    }
}
