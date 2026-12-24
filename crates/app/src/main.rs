//! Entry point of the music player.

// No console window in release builds on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod appearance_bridge;
mod bridge;
mod covers;
mod format;
mod i18n;
mod icon_refresh;
mod import_bridge;
mod library_bridge;
mod logging;
mod media_controls;
mod obs_bridge;
mod obs_import;
mod overlay;
mod overlay_files;
mod sound_hub;
mod update_bridge;
mod window_chrome;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use music_core::extensions::Extensions;
use music_core::library::Library;
use music_core::{AppPaths, Config, CoreError};
use slint::ComponentHandle;

use crate::bridge::UiBridge;
use crate::import_bridge::ImportBridge;
use crate::library_bridge::LibraryBridge;
use crate::obs_bridge::ObsBridge;

/// Library database file inside the data directory.
const LIBRARY_DB_FILE: &str = "library.db";

/// Cover thumbnails folder inside the cache directory.
const COVERS_DIR: &str = "covers";

/// How often the playback session is saved while running.
const SESSION_AUTOSAVE: std::time::Duration = std::time::Duration::from_secs(15);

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
    let config = Rc::new(RefCell::new(outcome.config));
    let _extensions = Extensions::from_config(&config.borrow().extensions);
    let initial_volume = config.borrow().playback.volume;

    let db_path = paths.data_dir.join(LIBRARY_DB_FILE);
    let library = open_library(&db_path, paths.cache_dir.join(COVERS_DIR));

    let window = AppWindow::new()?;
    appearance_bridge::install(&window, config.clone(), paths.config_file.clone());
    window_chrome::install(&window);
    update_bridge::install(&window, config.clone(), paths.config_file.clone());
    let bridge = UiBridge::install(&window, initial_volume)?;
    let library_bridge = LibraryBridge::install(
        &window,
        library,
        db_path,
        config.clone(),
        paths.config_file.clone(),
        bridge.command_sender(),
    );

    let import_bridge = ImportBridge::install(
        &window,
        config.clone(),
        paths.config_file.clone(),
        &paths.data_dir,
        &library_bridge,
    );

    // One reader of the sound statistics for the overlay and OBS.
    let sound = sound_hub::SoundHub::new(bridge.sound_levels());

    let obs_bridge = ObsBridge::install(
        &window,
        config.clone(),
        paths.config_file.clone(),
        &paths.data_dir,
        &paths.cache_dir,
        sound.clone(),
    );

    let overlay = overlay::Overlay::install(
        &window,
        config.clone(),
        paths.config_file.clone(),
        &paths.cache_dir,
        sound,
    );
    // With the overlay open, closing the main window would leave a window
    // behind: closing the player always ends the app.
    window.window().on_close_requested(|| {
        let _ = slint::quit_event_loop();
        slint::CloseRequestResponse::HideWindow
    });

    let weak_library = Rc::downgrade(&library_bridge);
    let weak_obs = Rc::downgrade(&obs_bridge);
    bridge.set_track_listener(Box::new(move |track| {
        if let Some(library) = weak_library.upgrade() {
            library.on_track_changed(track);
        }
        if let Some(obs) = weak_obs.upgrade() {
            obs.on_track_changed(track);
        }
    }));
    let weak_obs = Rc::downgrade(&obs_bridge);
    bridge.set_state_listener(Box::new(move |state| {
        if let Some(obs) = weak_obs.upgrade() {
            obs.on_state_changed(state);
        }
    }));
    let weak_obs = Rc::downgrade(&obs_bridge);
    bridge.set_position_listener(Box::new(move |position, duration| {
        if let Some(obs) = weak_obs.upgrade() {
            obs.on_position(position, duration);
        }
    }));

    window.show()?;
    icon_refresh::after_update(&paths.cache_dir);
    attach_media_controls_when_ready(&window, &bridge, MEDIA_ATTACH_ATTEMPTS);

    // Files passed on the command line win over the saved session.
    let files: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    if files.is_empty() {
        library_bridge.restore_session();
    } else {
        library_bridge.play_paths(&files);
    }
    library_bridge.start_background_work();

    // Save the session regularly: an installer upgrade may close the app
    // without giving it a chance to save on exit.
    let autosave = slint::Timer::default();
    let (weak_player, weak_library) = (Rc::downgrade(&bridge), Rc::downgrade(&library_bridge));
    autosave.start(slint::TimerMode::Repeated, SESSION_AUTOSAVE, move || {
        if let (Some(player), Some(library)) = (weak_player.upgrade(), weak_library.upgrade()) {
            library.save_session(&player.session_state());
        }
    });

    slint::run_event_loop()?;
    autosave.stop();
    window.hide()?;
    drop(overlay);

    // Persist the session and preferences changed while running.
    library_bridge.save_session(&bridge.session_state());
    import_bridge.shutdown();
    // Clears the stream overlay: the player is closing.
    obs_bridge.shutdown();
    library_bridge.shutdown();
    let volume = bridge.volume();
    drop(bridge);
    UiBridge::uninstall();
    // Playback has stopped: names given to the last song can reach its file.
    library_bridge.flush_tag_writes();
    let mut config = config.borrow_mut();
    if (config.playback.volume - volume).abs() > f32::EPSILON {
        config.playback.volume = volume;
        if let Err(e) = config.save(&paths.config_file) {
            log::warn!("cannot save config: {e}");
        }
    }

    log::info!("shutting down");
    Ok(())
}

/// Opens the library database. A corrupt file is set aside and replaced; as
/// a last resort an in-memory library keeps the app usable.
fn open_library(db_path: &Path, covers_dir: PathBuf) -> Library {
    match Library::open(db_path, covers_dir.clone()) {
        Ok(library) => return library,
        Err(e) => log::warn!("cannot open library database: {e}"),
    }
    let backup = db_path.with_extension("db.broken");
    if std::fs::rename(db_path, &backup).is_ok() {
        log::warn!("moved unreadable database to {}", backup.display());
        if let Ok(library) = Library::open(db_path, covers_dir.clone()) {
            return library;
        }
    }
    match Library::open_in_memory(covers_dir) {
        Ok(library) => library,
        Err(e) => {
            // SQLite in memory failing means the process is in deep trouble.
            log::error!("cannot create in-memory library: {e}");
            std::process::exit(1);
        }
    }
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
