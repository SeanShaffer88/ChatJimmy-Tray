//! HKCU Run-key autostart helpers (v0.2.0: extracted from main.rs).
//! Autostart state lives ONLY in the registry value — read live on
//! every query, never cached in the config file.

use std::ptr::null_mut;
use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_SZ,
};

const RUN_KEY_PATH: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const RUN_VALUE_NAME: &str = "ChatJimmy Tray";

fn wide_z(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// True when the "ChatJimmy Tray" Run value exists for this user.
pub fn autostart_enabled() -> bool {
    unsafe {
        let subkey = wide_z(RUN_KEY_PATH);
        let value = wide_z(RUN_VALUE_NAME);
        let mut hkey: HKEY = null_mut();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            0,
            KEY_QUERY_VALUE,
            &mut hkey,
        ) != ERROR_SUCCESS
        {
            return false;
        }
        let mut cb: u32 = 0;
        let rc = RegQueryValueExW(
            hkey,
            value.as_ptr(),
            null_mut(),
            null_mut(),
            null_mut(),
            &mut cb,
        );
        RegCloseKey(hkey);
        rc == ERROR_SUCCESS && cb > 0
    }
}

/// Create or delete the Run value. When enabling, the value is the
/// quoted path of the currently running exe.
pub fn set_autostart(on: bool) -> Result<(), String> {
    let result = unsafe {
        let subkey = wide_z(RUN_KEY_PATH);
        let value = wide_z(RUN_VALUE_NAME);
        let mut hkey: HKEY = null_mut();
        let rc = RegOpenKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            0,
            KEY_SET_VALUE,
            &mut hkey,
        );
        if rc != ERROR_SUCCESS {
            Err(format!("RegOpenKeyExW(Run) failed: error {rc}"))
        } else {
            let inner = if on {
                match std::env::current_exe() {
                    Ok(exe) => {
                        let quoted = wide_z(&format!("\"{}\"", exe.display()));
                        let rc = RegSetValueExW(
                            hkey,
                            value.as_ptr(),
                            0,
                            REG_SZ,
                            quoted.as_ptr() as *const u8,
                            (quoted.len() * std::mem::size_of::<u16>()) as u32,
                        );
                        if rc == ERROR_SUCCESS {
                            Ok(())
                        } else {
                            Err(format!("RegSetValueExW(Run) failed: error {rc}"))
                        }
                    }
                    Err(e) => Err(format!("current_exe failed: {e}")),
                }
            } else {
                let rc = RegDeleteValueW(hkey, value.as_ptr());
                // ERROR_FILE_NOT_FOUND (2): already off — not an error.
                if rc == ERROR_SUCCESS || rc == 2 {
                    Ok(())
                } else {
                    Err(format!("RegDeleteValueW(Run) failed: error {rc}"))
                }
            };
            RegCloseKey(hkey);
            inner
        }
    };
    if result.is_ok() {
        crate::log::info(&format!(
            "autostart: {}",
            if on { "enabled" } else { "disabled" }
        ));
    }
    result
}
