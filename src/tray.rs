use std::ptr::null_mut;
use windows_sys::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    CreateBitmap, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, SelectObject,
    BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, RGBQUAD,
};
use windows_sys::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, DestroyIcon, DestroyMenu, GetCursorPos,
    SetForegroundWindow, TrackPopupMenu, HICON, HMENU, ICONINFO, MF_CHECKED, MF_SEPARATOR,
    MF_STRING, MF_UNCHECKED, TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RIGHTBUTTON, WM_LBUTTONUP,
    WM_RBUTTONUP,
};

pub const WM_TRAYICON: u32 = 0x0400 + 50;
pub const CMD_TRAY_TOGGLE: usize = 2001;
pub const CMD_TRAY_CLEAR: usize = 2002;
pub const CMD_TRAY_CONFIG: usize = 2003;
pub const CMD_TRAY_EXIT: usize = 2004;
pub const CMD_TRAY_LOG: usize = 2005;
pub const CMD_TRAY_AUTOSTART: usize = 2006;
pub const CMD_TRAY_START_MIN: usize = 2007;

pub struct TrayIcon {
    hwnd: HWND,
    hicon: HICON,
    uid: u32,
}

impl TrayIcon {
    pub fn new(hwnd: HWND, uid: u32) -> Result<Self, String> {
        let hicon = create_crimson_j_icon(32)?;
        let mut tray = Self { hwnd, hicon, uid };
        tray.add()?;
        Ok(tray)
    }

    pub fn add(&mut self) -> Result<(), String> {
        let mut nid = self.base_nid();
        nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        nid.uCallbackMessage = WM_TRAYICON;
        nid.hIcon = self.hicon;
        set_tip(&mut nid, "ChatJimmy AI");
        let ok = unsafe { Shell_NotifyIconW(NIM_ADD, &nid) };
        if ok == 0 {
            Err("Shell_NotifyIconW(NIM_ADD) failed".to_string())
        } else {
            Ok(())
        }
    }

    pub fn update_tooltip(&self, tip: &str) {
        let mut nid = self.base_nid();
        nid.uFlags = NIF_TIP;
        set_tip(&mut nid, tip);
        unsafe {
            Shell_NotifyIconW(NIM_MODIFY, &nid);
        }
    }

    /// The menu is rebuilt on every open, so the v0.1.8 toggle items
    /// are checked from the LIVE state passed in (autostart = the HKCU
    /// Run value, start_minimized = the config flag).
    pub fn show_context_menu(&self, autostart_on: bool, start_minimized_on: bool) {
        let mut pt = POINT { x: 0, y: 0 };
        unsafe {
            GetCursorPos(&mut pt);
        }
        let menu = unsafe { CreatePopupMenu() };
        if menu.is_null() {
            return;
        }
        unsafe {
            append_item(menu, CMD_TRAY_TOGGLE, "Show / Hide ChatJimmy");
            append_item(menu, CMD_TRAY_CLEAR, "Clear Chat  (Ctrl+L)");
            append_item(menu, CMD_TRAY_CONFIG, "Open config.toml");
            append_item(menu, CMD_TRAY_LOG, "Open Log File");
            AppendMenuW(menu, MF_SEPARATOR, 0, null_mut());
            append_check_item(menu, CMD_TRAY_AUTOSTART, "Start with Windows", autostart_on);
            append_check_item(
                menu,
                CMD_TRAY_START_MIN,
                "Start minimized",
                start_minimized_on,
            );
            AppendMenuW(menu, MF_SEPARATOR, 0, null_mut());
            append_item(menu, CMD_TRAY_EXIT, "Exit");
            SetForegroundWindow(self.hwnd);
            TrackPopupMenu(
                menu,
                TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RIGHTBUTTON,
                pt.x,
                pt.y,
                0,
                self.hwnd,
                null_mut(),
            );
            DestroyMenu(menu);
        }
    }

    fn base_nid(&self) -> NOTIFYICONDATAW {
        let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
        nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = self.hwnd;
        nid.uID = self.uid;
        nid
    }
}

impl Drop for TrayIcon {
    fn drop(&mut self) {
        let nid = self.base_nid();
        unsafe {
            Shell_NotifyIconW(NIM_DELETE, &nid);
            if !self.hicon.is_null() {
                DestroyIcon(self.hicon);
            }
        }
    }
}

fn append_item(menu: HMENU, id: usize, text: &str) {
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        AppendMenuW(menu, MF_STRING, id, wide.as_ptr());
    }
}

fn append_check_item(menu: HMENU, id: usize, text: &str, checked: bool) {
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let flags = MF_STRING | if checked { MF_CHECKED } else { MF_UNCHECKED };
    unsafe {
        AppendMenuW(menu, flags, id, wide.as_ptr());
    }
}

fn set_tip(nid: &mut NOTIFYICONDATAW, text: &str) {
    let wide: Vec<u16> = text.encode_utf16().take(126).collect();
    for (dst, &src) in nid.szTip.iter_mut().zip(wide.iter()) {
        *dst = src;
    }
    if wide.len() < nid.szTip.len() {
        nid.szTip[wide.len()] = 0;
    }
}

/// Generates a crisp charcoal (#18191C) badge with a crimson (#D93848) 'J'.
fn create_crimson_j_icon(size: i32) -> Result<HICON, String> {
    let hdc = unsafe { CreateCompatibleDC(null_mut()) };
    if hdc.is_null() {
        return Err("CreateCompatibleDC failed".to_string());
    }
    let mut bmi: BITMAPINFO = unsafe { std::mem::zeroed() };
    bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    bmi.bmiHeader.biWidth = size;
    bmi.bmiHeader.biHeight = -size;
    bmi.bmiHeader.biPlanes = 1;
    bmi.bmiHeader.biBitCount = 32;
    bmi.bmiHeader.biCompression = BI_RGB;
    let mut bits: *mut std::ffi::c_void = null_mut();
    let hbm_color =
        unsafe { CreateDIBSection(hdc, &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0) };
    if hbm_color.is_null() || bits.is_null() {
        unsafe { DeleteDC(hdc) };
        return Err("CreateDIBSection failed".to_string());
    }
    let pixels =
        unsafe { std::slice::from_raw_parts_mut(bits as *mut RGBQUAD, (size * size) as usize) };
    let pad = (size / 8).max(2);
    let r_inner = size - pad;
    let bar_top = size / 5;
    let bar_h = (size / 6).max(3);
    let stem_w = (size / 5).max(3);
    let stem_x = (size * 3) / 5;
    let hook_bottom = (size * 4) / 5;
    let hook_left = size / 4;
    for y in 0..size {
        for x in 0..size {
            let idx = (y * size + x) as usize;
            let in_badge = x >= pad && x < r_inner && y >= pad && y < r_inner;
            if !in_badge {
                pixels[idx] = RGBQUAD {
                    rgbBlue: 0,
                    rgbGreen: 0,
                    rgbRed: 0,
                    rgbReserved: 0,
                };
                continue;
            }
            let in_top_bar =
                y >= bar_top && y < bar_top + bar_h && x >= size / 3 && x <= (size * 4) / 5;
            let in_stem = x >= stem_x && x < stem_x + stem_w && y >= bar_top && y < hook_bottom;
            let in_hook_bottom = y >= hook_bottom - bar_h
                && y < hook_bottom
                && x >= hook_left
                && x < stem_x + stem_w;
            let in_hook_left =
                x >= hook_left && x < hook_left + stem_w && y >= (size * 3) / 5 && y < hook_bottom;
            if in_top_bar || in_stem || in_hook_bottom || in_hook_left {
                pixels[idx] = RGBQUAD {
                    rgbBlue: 0x48,
                    rgbGreen: 0x38,
                    rgbRed: 0xD9,
                    rgbReserved: 0xFF,
                };
            } else {
                pixels[idx] = RGBQUAD {
                    rgbBlue: 0x1C,
                    rgbGreen: 0x19,
                    rgbRed: 0x18,
                    rgbReserved: 0xFF,
                };
            }
        }
    }
    let hbm_mask = unsafe { CreateBitmap(size, size, 1, 1, null_mut()) };
    let old = unsafe { SelectObject(hdc, hbm_color) };
    let mut ii: ICONINFO = unsafe { std::mem::zeroed() };
    ii.fIcon = 1;
    ii.hbmMask = hbm_mask;
    ii.hbmColor = hbm_color;
    let hicon = unsafe { CreateIconIndirect(&ii) };
    unsafe {
        SelectObject(hdc, old);
        DeleteObject(hbm_color);
        DeleteObject(hbm_mask);
        DeleteDC(hdc);
    }
    if hicon.is_null() {
        Err("CreateIconIndirect failed".to_string())
    } else {
        Ok(hicon)
    }
}

pub fn decode_tray_lparam(lparam: LPARAM) -> u32 {
    (lparam as u32) & 0xFFFF
}

pub fn is_tray_click_toggle(wparam: WPARAM, lparam: LPARAM) -> bool {
    let _ = wparam;
    decode_tray_lparam(lparam) == WM_LBUTTONUP
}

pub fn is_tray_right_click(lparam: LPARAM) -> bool {
    decode_tray_lparam(lparam) == WM_RBUTTONUP
}

/// Human-readable name for a decoded tray-callback mouse message (logging).
pub fn mouse_msg_name(msg: u32) -> &'static str {
    match msg {
        0x0200 => "WM_MOUSEMOVE",
        0x0201 => "WM_LBUTTONDOWN",
        0x0202 => "WM_LBUTTONUP",
        0x0203 => "WM_LBUTTONDBLCLK",
        0x0204 => "WM_RBUTTONDOWN",
        0x0205 => "WM_RBUTTONUP",
        0x0206 => "WM_RBUTTONDBLCLK",
        0x0207 => "WM_MBUTTONDOWN",
        0x0208 => "WM_MBUTTONUP",
        0x007B => "WM_CONTEXTMENU",
        0x0400 => "NIN_SELECT",
        0x0401 => "NIN_KEYSELECT",
        0x0402 => "NIN_BALLOONSHOW",
        0x0403 => "NIN_BALLOONHIDE",
        0x0404 => "NIN_BALLOONTIMEOUT",
        0x0405 => "NIN_BALLOONUSERCLICK",
        0x0406 => "NIN_POPUPOPEN",
        0x0407 => "NIN_POPUPCLOSE",
        _ => "unknown",
    }
}

/// Human-readable name for a tray menu command id (logging).
pub fn command_name(cmd: usize) -> &'static str {
    match cmd {
        CMD_TRAY_TOGGLE => "Show / Hide",
        CMD_TRAY_CLEAR => "Clear Chat",
        CMD_TRAY_CONFIG => "Open Config",
        CMD_TRAY_LOG => "Open Log File",
        CMD_TRAY_AUTOSTART => "Start with Windows",
        CMD_TRAY_START_MIN => "Start minimized",
        CMD_TRAY_EXIT => "Exit",
        _ => "unknown",
    }
}

// SAFETY: TrayIcon is only used on the UI thread behind a Mutex.
unsafe impl Send for TrayIcon {}
unsafe impl Sync for TrayIcon {}
