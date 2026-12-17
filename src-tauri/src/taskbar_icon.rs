//! Makes the taskbar show the icon of the version that is running.
//!
//! Windows links a window to its Start menu shortcut through an "app ID", and then shows
//! the icon it remembers for that ID. After an update that can still be the old icon. So
//! the window gets an ID of its own, which no shortcut has. Then Windows asks the window
//! for its icon instead.

use std::error::Error;

use tauri::WebviewWindow;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
use windows::Win32::UI::WindowsAndMessaging::{
    ICON_BIG, IMAGE_ICON, LR_SHARED, LoadImageW, SendMessageW, WM_SETICON,
};
use windows::core::{PCWSTR, w};

/// Must be different from `identifier` in tauri.conf.json, which the shortcuts use.
const APP_ID: PCWSTR = w!("com.saveship.desktop.window");
/// The number Tauri gives the icon inside `saveship.exe`.
const ICON_ID: usize = 32512;
/// In pixels. Windows makes it smaller where needed.
const SIZE: i32 = 48;

// `unsafe` marks calls into Windows itself, which Rust can't check for mistakes.

/// Has to run before the first window is made.
pub fn use_own_app_id() {
    // If it fails, only the icon can be wrong.
    let _ = unsafe { SetCurrentProcessExplicitAppUserModelID(APP_ID) };
}

/// Sets the window's large icon, the one for the taskbar. Tauri only sets the small one.
pub fn set(window: &WebviewWindow) -> Result<(), Box<dyn Error>> {
    let hwnd = window.hwnd()?;
    unsafe {
        let exe = GetModuleHandleW(None)?;
        let name = PCWSTR(ICON_ID as *const u16);
        // "Shared" means Windows looks after the icon, so there is nothing to clean up.
        let icon = LoadImageW(Some(exe.into()), name, IMAGE_ICON, SIZE, SIZE, LR_SHARED)?;
        let icon = LPARAM(icon.0 as isize);
        SendMessageW(
            hwnd,
            WM_SETICON,
            Some(WPARAM(ICON_BIG as usize)),
            Some(icon),
        );
    }
    Ok(())
}
