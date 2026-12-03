//! Entry point of the music player.

// No console window in release builds on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod logging;

use music_core::extensions::Extensions;
use music_core::{AppPaths, Config, CoreError};

slint::include_modules!();

/// Fatal startup failures. Everything else is logged and recovered from.
#[derive(Debug, thiserror::Error)]
enum AppError {
    #[error(transparent)]
    Core(#[from] CoreError),

    #[error("UI platform error: {0}")]
    Platform(#[from] slint::PlatformError),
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
    log::info!("starting v{}", env!("CARGO_PKG_VERSION"));

    let outcome = Config::load_or_default(&paths.config_file);
    if let Some(warning) = &outcome.warning {
        log::warn!("using default config: {warning}");
    }
    let config = outcome.config;
    let _extensions = Extensions::from_config(&config.extensions);

    let window = AppWindow::new()?;
    window.on_search_edited(|query| {
        log::debug!("search: {query}");
    });

    window.run()?;
    log::info!("shutting down");
    Ok(())
}
