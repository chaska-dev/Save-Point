//! Entry point of the music player.

// No console window in release builds on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod bridge;
mod logging;
mod media_controls;

use std::path::PathBuf;

use music_core::extensions::Extensions;
use music_core::{AppPaths, Config, CoreError};
use slint::ComponentHandle;

use crate::bridge::UiBridge;

slint::include_modules!();

/// Fatal startup failures. Everything else is logged and recovered from.
#[derive(Debug, thiserror::Error)]
enum AppError {
    #[error(transparent)]
    Core(#[from] CoreError),

    #[error("UI platform error: {0}")]
    Platform(#[from] slint::PlatformError),

    #[error("cannot start the player: {0}")]
    Player(#[from] std::io::Error),
}

fn main() {
    if let Err(error) = run() {
        log::error!("fatal: {error}");
        eprintln!("fatal: {error}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), AppError> {
    let paths = AppPaths::resolve()?;
    paths.ensure_dirs()?;
    logging::init(&paths.data_dir);
    install_panic_logger();
    log::info!("starting v{}", env!("CARGO_PKG_VERSION"));

    let outcome = Config::load_or_default(&paths.config_file);
    if let Some(warning) = &outcome.warning {
        log::warn!("using default config: {warning}");
    }
    let mut config = outcome.config;
    let _extensions = Extensions::from_config(&config.extensions);

    let window = AppWindow::new()?;
    window.on_search_edited(|query| {
        log::debug!("search: {query}");
    });

    let bridge = UiBridge::install(&window, config.playback.volume)?;

    window.show()?;
    attach_media_controls_when_ready(&window, &bridge, MEDIA_ATTACH_ATTEMPTS);

    let files: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    if !files.is_empty() {
        bridge.open_paths(&files);
    }

    slint::run_event_loop()?;
    window.hide()?;

    // Persist preferences changed during the session.
    let volume = bridge.volume();
    drop(bridge);
    UiBridge::uninstall();
    if (config.playback.volume - volume).abs() > f32::EPSILON {
        config.playback.volume = volume;
        if let Err(e) = config.save(&paths.config_file) {
            log::warn!("cannot save config: {e}");
        }
    }

    log::info!("shutting down");
    Ok(())
}

/// Retries while waiting for the native window to exist.
const MEDIA_ATTACH_ATTEMPTS: u32 = 20;
const MEDIA_ATTACH_RETRY: std::time::Duration = std::time::Duration::from_millis(50);

/// The native window is created lazily inside the event loop, so the media
/// controls (which need its handle on Windows) are attached from a timer,
/// retrying briefly until the handle is available.
fn attach_media_controls_when_ready(
    window: &AppWindow,
    bridge: &std::rc::Rc<UiBridge>,
    attempts_left: u32,
) {
    let window_weak = window.as_weak();
    let bridge_weak = std::rc::Rc::downgrade(bridge);
    slint::Timer::single_shot(MEDIA_ATTACH_RETRY, move || {
        let (Some(window), Some(bridge)) = (window_weak.upgrade(), bridge_weak.upgrade()) else {
            return;
        };
        let handle = native_window_handle(&window);
        if handle.is_some() || !cfg!(windows) || attempts_left == 0 {
            bridge.attach_media_controls(handle);
        } else {
            attach_media_controls_when_ready(&window, &bridge, attempts_left - 1);
        }
    });
}

/// Routes panic messages to the log file (release builds have no console).
fn install_panic_logger() {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        log::error!("panic: {info}");
        default_hook(info);
    }));
}

/// The Win32 window handle, needed by the Windows media overlay.
#[cfg(windows)]
fn native_window_handle(window: &AppWindow) -> Option<*mut std::ffi::c_void> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let handle = window.window().window_handle();
    match handle.window_handle().map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Win32(win32)) => Some(win32.hwnd.get() as *mut std::ffi::c_void),
        _ => None,
    }
}

#[cfg(not(windows))]
fn native_window_handle(_window: &AppWindow) -> Option<*mut std::ffi::c_void> {
    None
}
