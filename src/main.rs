#![cfg_attr(windows, windows_subsystem = "windows")]

mod client;
mod config;
#[cfg(windows)]
mod renderer;
#[cfg(windows)]
mod tray;

use client::{send_chat, ChatMessage};
use config::{clean_local_data, data_dir, load_or_create_config};

#[cfg(not(windows))]
fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!(
            "ChatJimmy Tray v0.1.0\nUsage:\n  chatjimmy-tray.exe                     Run tray popup client\n  chatjimmy-tray.exe --headless \"...\"    Send single prompt via CLI\n  chatjimmy-tray.exe --clean             Remove local data/ directory"
        );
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

#[cfg(not(windows))]
fn run_headless_prompt(prompt: &str) -> i32 {
    let dir = data_dir();
    let cfg = load_or_create_config(&dir);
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
            println!("{reply}");
            0
        }
        Err(err) => {
            eprintln!("{err}");
            1
        }
    }
}

#[cfg(windows)]
fn run_headless_prompt(prompt: &str) -> i32 {
    let dir = data_dir();
    let cfg = load_or_create_config(&dir);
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
            println!("{reply}");
            0
        }
        Err(err) => {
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
    use std::path::PathBuf;
    use std::ptr::null_mut;
    use std::sync::{Arc, Mutex};
    use tray::{
        is_tray_click_toggle, is_tray_right_click, TrayIcon, CMD_TRAY_CLEAR, CMD_TRAY_CONFIG,
        CMD_TRAY_EXIT, CMD_TRAY_TOGGLE, WM_TRAYICON,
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
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::Threading::{
        CreateMutexW, GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
    };
    use windows_sys::Win32::UI::HiDpi::{
        GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
    };
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetKeyState, SetFocus, VK_BACK, VK_CONTROL, VK_ESCAPE, VK_RETURN, VK_SHIFT,
    };
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DispatchMessageW, GetClientRect, GetCursorPos,
        GetMessageW, GetWindowLongPtrW, IsWindowVisible, KillTimer, PostMessageW, PostQuitMessage,
        RegisterClassExW, RegisterWindowMessageW, SetForegroundWindow, SetTimer, SetWindowLongPtrW,
        SetWindowPos, ShowWindow, TranslateMessage, CREATESTRUCTW, CW_USEDEFAULT, GWLP_USERDATA,
        HTCAPTION, HWND_TOPMOST, MSG, SWP_NOACTIVATE, SW_HIDE, SW_SHOW, WHEEL_DELTA, WM_CHAR,
        WM_CLOSE, WM_COMMAND, WM_CREATE, WM_DESTROY, WM_KEYDOWN, WM_KILLFOCUS, WM_LBUTTONDOWN,
        WM_MOUSEWHEEL, WM_NCHITTEST, WM_PAINT, WM_SETFOCUS, WM_SIZE, WM_TIMER, WNDCLASSEXW,
        WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
    };

    pub const WM_CHAT_REPLY: u32 = 0x0400 + 101;
    pub const WM_CHAT_ERROR: u32 = 0x0400 + 102;
    const TIMER_HIDE_DEBOUNCE: usize = 1;

    pub struct AppState {
        data_dir: PathBuf,
        config: AppConfig,
        messages: Vec<ChatMessage>,
        input: String,
        sending: bool,
        status_msg: Option<String>,
        scroll_offset: f32,
        input_focused: bool,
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

    fn show_popup(hwnd: HWND, state: &mut AppState) {
        unsafe { KillTimer(hwnd, TIMER_HIDE_DEBOUNCE) };
        position_above_tray(hwnd, state.config.popup_width, state.config.popup_height);
        state.input_focused = true;
        unsafe {
            ShowWindow(hwnd, SW_SHOW);
            SetForegroundWindow(hwnd);
            SetFocus(hwnd);
            InvalidateRect(hwnd, null_mut(), 0);
        }
    }

    fn hide_popup(hwnd: HWND, state: &mut AppState) {
        unsafe {
            KillTimer(hwnd, TIMER_HIDE_DEBOUNCE);
            ShowWindow(hwnd, SW_HIDE);
        }
        state.input_focused = false;
    }

    fn submit_current_input(hwnd: HWND, state: &mut AppState) {
        if state.sending {
            return;
        }
        let text = state.input.trim().to_string();
        if text.is_empty() {
            return;
        }
        // Preserve draft on failure: keep a copy; on error it is restored.
        let draft = state.input.clone();
        state.status_msg = None;
        state.input.clear();
        state.sending = true;
        state.messages.push(ChatMessage {
            role: "user".to_string(),
            content: text,
        });
        state.persist_if_enabled();
        state.scroll_offset = 1e6;
        if let Some(tray) = &state.tray {
            tray.update_tooltip("ChatJimmy AI - Thinking...");
        }
        unsafe { InvalidateRect(hwnd, null_mut(), 0) };
        let endpoint = state.config.endpoint.clone();
        let model = state.config.model.clone();
        let sys_prompt = state.config.system_prompt.clone();
        let top_k = state.config.top_k;
        let snapshot = state.messages.clone();
        let hwnd_raw = hwnd as isize;
        std::thread::spawn(move || {
            unsafe {
                SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
            }
            let target_hwnd = hwnd_raw as HWND;
            match send_chat(&endpoint, &model, &sys_prompt, top_k, &snapshot) {
                Ok(reply) => {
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
                    // Pack draft + error so UI can restore the draft.
                    let boxed = Box::new(format!("{draft}\u{1}\u{1}{err}"));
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

    fn clear_conversation(hwnd: HWND, state: &mut AppState) {
        state.messages.clear();
        state.status_msg = None;
        state.scroll_offset = 0.0;
        state.persist_if_enabled();
        unsafe { InvalidateRect(hwnd, null_mut(), 0) };
    }

    fn open_config_file(state: &AppState) {
        let path = config::config_path(&state.data_dir);
        let _ = load_or_create_config(&state.data_dir);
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
            if let Ok(mut g) = state_mutex.lock() {
                if let Some(tray) = &mut g.tray {
                    let _ = tray.add();
                }
            }
            return 0;
        }
        match msg {
            WM_TRAYICON => {
                if is_tray_click_toggle(wparam, lparam) {
                    let mut g = state_mutex.lock().unwrap();
                    if IsWindowVisible(hwnd) != 0 {
                        hide_popup(hwnd, &mut g);
                    } else {
                        show_popup(hwnd, &mut g);
                    }
                } else if is_tray_right_click(lparam) {
                    let g = state_mutex.lock().unwrap();
                    if let Some(tray) = &g.tray {
                        tray.show_context_menu();
                    }
                }
                0
            }
            WM_COMMAND => {
                let cmd = wparam & 0xFFFF;
                let mut g = state_mutex.lock().unwrap();
                match cmd {
                    CMD_TRAY_TOGGLE => {
                        if IsWindowVisible(hwnd) != 0 {
                            hide_popup(hwnd, &mut g);
                        } else {
                            show_popup(hwnd, &mut g);
                        }
                    }
                    CMD_TRAY_CLEAR => clear_conversation(hwnd, &mut g),
                    CMD_TRAY_CONFIG => open_config_file(&g),
                    CMD_TRAY_EXIT => {
                        g.tray = None;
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
                if (0.0..40.0).contains(&cy) && !in_collapse {
                    return HTCAPTION as LRESULT;
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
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
                let mut g = state_mutex.lock().unwrap();
                if g.renderer.is_none() {
                    if let Ok(r) = Renderer::new(hwnd) {
                        g.renderer = Some(r);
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
                if let Some(r) = &mut g.renderer {
                    r.paint(
                        hwnd,
                        &messages,
                        &input,
                        sending,
                        status.as_deref(),
                        scroll,
                        focused,
                    );
                }
                0
            }
            WM_LBUTTONDOWN => {
                let x = ((lparam as u32) & 0xFFFF) as i16 as f32;
                let y = (((lparam as u32) >> 16) & 0xFFFF) as i16 as f32;
                let mut rc: RECT = std::mem::zeroed();
                GetClientRect(hwnd, &mut rc);
                let boxes = compute_hitboxes(
                    (rc.right - rc.left).max(1) as f32,
                    (rc.bottom - rc.top).max(1) as f32,
                );
                let mut g = state_mutex.lock().unwrap();
                if x >= boxes.collapse_btn.left
                    && x <= boxes.collapse_btn.right
                    && y >= boxes.collapse_btn.top
                    && y <= boxes.collapse_btn.bottom
                {
                    hide_popup(hwnd, &mut g);
                    return 0;
                }
                if x >= boxes.send_btn.left
                    && x <= boxes.send_btn.right
                    && y >= boxes.send_btn.top
                    && y <= boxes.send_btn.bottom
                {
                    submit_current_input(hwnd, &mut g);
                    return 0;
                }
                if x >= boxes.input_box.left
                    && x <= boxes.input_box.right
                    && y >= boxes.input_box.top
                    && y <= boxes.input_box.bottom
                {
                    g.input_focused = true;
                    InvalidateRect(hwnd, null_mut(), 0);
                }
                0
            }
            WM_MOUSEWHEEL => {
                let delta = (((wparam >> 16) as u16) as i16) as f32 / (WHEEL_DELTA as f32);
                let mut g = state_mutex.lock().unwrap();
                g.scroll_offset = (g.scroll_offset - delta * 36.0).clamp(0.0, 1e6);
                InvalidateRect(hwnd, null_mut(), 0);
                0
            }
            WM_KEYDOWN => {
                let vk = wparam as u32;
                let ctrl = (GetKeyState(VK_CONTROL as i32) as u16) & 0x8000 != 0;
                let shift = (GetKeyState(VK_SHIFT as i32) as u16) & 0x8000 != 0;
                let mut g = state_mutex.lock().unwrap();
                if vk == VK_ESCAPE as u32 {
                    hide_popup(hwnd, &mut g);
                    return 0;
                }
                if ctrl && vk == b'L' as u32 {
                    clear_conversation(hwnd, &mut g);
                    return 0;
                }
                if vk == VK_RETURN as u32 {
                    if shift {
                        g.input.push('\n');
                        InvalidateRect(hwnd, null_mut(), 0);
                    } else {
                        submit_current_input(hwnd, &mut g);
                    }
                    return 0;
                }
                if vk == VK_BACK as u32 {
                    g.input.pop();
                    InvalidateRect(hwnd, null_mut(), 0);
                    return 0;
                }
                0
            }
            WM_CHAR => {
                let ch_u32 = wparam as u32;
                // Return arrives as WM_CHAR 13 too; Enter is handled in
                // WM_KEYDOWN, so skip CR/LF here to avoid double-send.
                if ch_u32 >= 0x20 && ch_u32 != 0x7F {
                    if let Some(ch) = char::from_u32(ch_u32) {
                        let mut g = state_mutex.lock().unwrap();
                        g.input.push(ch);
                        InvalidateRect(hwnd, null_mut(), 0);
                    }
                }
                0
            }
            WM_SETFOCUS => {
                let mut g = state_mutex.lock().unwrap();
                KillTimer(hwnd, TIMER_HIDE_DEBOUNCE);
                g.input_focused = true;
                InvalidateRect(hwnd, null_mut(), 0);
                0
            }
            WM_KILLFOCUS => {
                let hide_on_blur = {
                    let mut g = state_mutex.lock().unwrap();
                    g.input_focused = false;
                    InvalidateRect(hwnd, null_mut(), 0);
                    g.config.hide_on_focus_loss
                };
                if hide_on_blur {
                    SetTimer(hwnd, TIMER_HIDE_DEBOUNCE, 120, None);
                }
                0
            }
            WM_TIMER => {
                if wparam == TIMER_HIDE_DEBOUNCE {
                    KillTimer(hwnd, TIMER_HIDE_DEBOUNCE);
                    let mut g = state_mutex.lock().unwrap();
                    if IsWindowVisible(hwnd) != 0 && !g.input_focused {
                        hide_popup(hwnd, &mut g);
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
                if let Some(tray) = &g.tray {
                    tray.update_tooltip("ChatJimmy AI");
                }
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
                if let Some(tray) = &g.tray {
                    tray.update_tooltip("ChatJimmy AI");
                }
                InvalidateRect(hwnd, null_mut(), 0);
                0
            }
            WM_CLOSE => {
                let mut g = state_mutex.lock().unwrap();
                hide_popup(hwnd, &mut g);
                0
            }
            WM_DESTROY => {
                if let Ok(mut g) = state_mutex.lock() {
                    g.tray = None;
                    g.renderer = None;
                }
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
            return true;
        }
        let last_err = unsafe { GetLastError() };
        last_err != 183 // ERROR_ALREADY_EXISTS
    }

    pub fn run() {
        let args: Vec<String> = std::env::args().collect();
        if args.iter().any(|a| a == "--help" || a == "-h") {
            println!(
                "ChatJimmy Tray v0.1.0\nUsage:\n  chatjimmy-tray.exe                     Run tray popup client\n  chatjimmy-tray.exe --headless \"...\"    Send single prompt via CLI\n  chatjimmy-tray.exe --clean             Remove local data/ directory"
            );
            return;
        }
        if args.iter().any(|a| a == "--clean" || a == "--uninstall") {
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
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
        if !ensure_single_instance() {
            return;
        }
        let state = Arc::new(Mutex::new(AppState::new()));
        let hinstance = unsafe { GetModuleHandleW(null_mut()) };
        let class_name: Vec<u16> = "ChatJimmyTrayPopupClass\0".encode_utf16().collect();
        let win_title: Vec<u16> = "ChatJimmy AI\0".encode_utf16().collect();
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            lpfnWndProc: Some(wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance,
            hIcon: null_mut(),
            hCursor: null_mut(),
            hbrBackground: null_mut(),
            lpszMenuName: null_mut(),
            lpszClassName: class_name.as_ptr(),
            hIconSm: null_mut(),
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
            unsafe {
                let _ = Arc::from_raw(arc_raw);
            }
            return;
        }
        let taskbar_msg = unsafe {
            let s: Vec<u16> = "TaskbarCreated\0".encode_utf16().collect();
            RegisterWindowMessageW(s.as_ptr())
        };
        if let Ok(mut g) = state.lock() {
            g.taskbar_created_msg = taskbar_msg;
            if let Ok(tray) = TrayIcon::new(hwnd, 1) {
                g.tray = Some(tray);
            }
        }
        {
            let mut g = state.lock().unwrap();
            show_popup(hwnd, &mut g);
        }
        let mut msg: MSG = unsafe { std::mem::zeroed() };
        unsafe {
            while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            let _ = Arc::from_raw(arc_raw);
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
}
