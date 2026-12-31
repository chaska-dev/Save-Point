//! Small helpers shared by the bridges: saving the settings, and what is
//! asked of the operating system.

use std::ffi::{OsStr, c_void};
use std::path::Path;

use music_core::Config;

/// Saves the settings. A failure is not fatal: they still apply until the
/// app closes.
pub fn save_config(config: &Config, file: &Path) {
    if let Err(e) = config.save(file) {
        log::warn!("cannot save config: {e}");
    }
}

/// Opens a web page or a folder with the program the system uses for it.
pub fn open(target: impl AsRef<OsStr>) {
    let target = target.as_ref();
    let opener = if cfg!(windows) {
        "explorer.exe"
    } else {
        "xdg-open"
    };
    if let Err(e) = std::process::Command::new(opener).arg(target).spawn() {
        log::warn!("cannot open {}: {e}", target.display());
    }
}

/// The Win32 handle of a window, once it exists.
#[cfg(windows)]
pub fn native_handle(window: &slint::Window) -> Option<*mut c_void> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let handle = window.window_handle();
    match handle.window_handle().map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Win32(win32)) => Some(win32.hwnd.get() as *mut c_void),
        _ => None,
    }
}

#[cfg(not(windows))]
pub fn native_handle(_window: &slint::Window) -> Option<*mut c_void> {
    None
}
