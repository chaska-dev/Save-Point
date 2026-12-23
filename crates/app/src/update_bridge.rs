//! Checks GitHub for a newer release, downloads its installer and hands over
//! to it, from Settings > About or from the notice of a new version.
//!
//! The check runs once shortly after the app opens, unless the user turned
//! the notice off, and whenever the button is pressed. Nothing is downloaded
//! until the user asks for the update. Each step runs on a
//! short-lived thread and reports back through the event loop. Installing
//! closes the app the normal way (so the session is saved); the installer
//! runs in passive mode and opens the new version when it is done.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use music_core::Config;
use music_core::update::{self, UpdateError};
use slint::ComponentHandle;

use crate::{AppWindow, UpdatePhase, UpdateState};

/// The author's GitHub profile, linked from the credit in About.
const AUTHOR_URL: &str = "https://github.com/chaska-dev";

/// Folder (in the system temp folder) that receives the installer.
const DOWNLOAD_DIR: &str = "SavePoint-update";

/// Wait before the check at startup, so it never slows the start down.
const STARTUP_CHECK_DELAY: Duration = Duration::from_secs(4);

pub fn install(window: &AppWindow, config: Rc<RefCell<Config>>, config_file: PathBuf) {
    let state = window.global::<UpdateState>();
    let notify = config.borrow().updates.notify;
    state.set_notify(notify);
    if notify {
        check_at_startup(window);
    }

    let weak = window.as_weak();
    state.on_set_notify(move |notify| {
        if let Some(window) = weak.upgrade() {
            let state = window.global::<UpdateState>();
            state.set_notify(notify);
            if !notify {
                state.set_prompt(false);
            }
        }
        let mut config = config.borrow_mut();
        config.updates.notify = notify;
        if let Err(e) = config.save(&config_file) {
            log::warn!("cannot save config: {e}");
        }
    });

    let weak = window.as_weak();
    state.on_check(move || {
        set(&weak, UpdatePhase::Checking);
        let weak = weak.clone();
        std::thread::spawn(move || {
            let result = update::latest_version();
            let _ = weak.upgrade_in_event_loop(move |window| show_check(&window, result));
        });
    });

    let weak = window.as_weak();
    state.on_install(move || {
        let Some(window) = weak.upgrade() else {
            return;
        };
        let version = window.global::<UpdateState>().get_latest().to_string();
        if version.is_empty() {
            return;
        }
        if !cfg!(windows) {
            // The installer is a Windows program: elsewhere, show the page.
            open_url(&update::release_page_url(&version));
            return;
        }
        set(&weak, UpdatePhase::Downloading);
        let weak = weak.clone();
        std::thread::spawn(move || {
            let folder = std::env::temp_dir().join(DOWNLOAD_DIR);
            let result = update::download_installer(&version, &folder);
            let _ = weak.upgrade_in_event_loop(move |window| run_installer(&window, result));
        });
    });

    state.on_open_author_page(|| open_url(AUTHOR_URL));

    let weak = window.as_weak();
    state.on_open_release_page(move || {
        if let Some(window) = weak.upgrade() {
            let version = window.global::<UpdateState>().get_latest();
            open_url(&update::release_page_url(&version));
        }
    });
}

/// Looks for a newer version in the background and announces it. Without a
/// newer version, or without a connection, nothing shows.
fn check_at_startup(window: &AppWindow) {
    let weak = window.as_weak();
    slint::Timer::single_shot(STARTUP_CHECK_DELAY, move || {
        std::thread::spawn(move || {
            let result = update::latest_version();
            let _ = weak.upgrade_in_event_loop(move |window| announce(&window, result));
        });
    });
}

fn announce(window: &AppWindow, result: Result<String, UpdateError>) {
    let state = window.global::<UpdateState>();
    // The user may have pressed the button, or turned the notice off,
    // meanwhile.
    if state.get_phase() != UpdatePhase::Idle || !state.get_notify() {
        return;
    }
    match result {
        Ok(latest) if update::is_newer(&latest, env!("CARGO_PKG_VERSION")) => {
            log::info!("version {latest} is available");
            state.set_latest(latest.into());
            state.set_phase(UpdatePhase::Available);
            state.set_prompt(true);
        }
        Ok(_) => {}
        Err(e) => log::info!("no update check at startup: {e}"),
    }
}

fn show_check(window: &AppWindow, result: Result<String, UpdateError>) {
    let state = window.global::<UpdateState>();
    match result {
        Ok(latest) => {
            let newer = update::is_newer(&latest, env!("CARGO_PKG_VERSION"));
            log::info!("update check: latest is {latest}");
            state.set_latest(latest.into());
            state.set_phase(if newer {
                UpdatePhase::Available
            } else {
                UpdatePhase::Current
            });
        }
        Err(e) => fail(&state, &e),
    }
}

fn run_installer(window: &AppWindow, result: Result<PathBuf, UpdateError>) {
    let state = window.global::<UpdateState>();
    let started = result.and_then(|installer| {
        log::info!("starting installer {}", installer.display());
        update::start_installer(&installer)
    });
    match started {
        Ok(()) => {
            state.set_phase(UpdatePhase::Installing);
            // Leave the event loop like a normal close, so the session and
            // settings are saved before the installer replaces the program.
            let _ = slint::quit_event_loop();
        }
        Err(e) => fail(&state, &e),
    }
}

fn fail(state: &UpdateState<'_>, error: &UpdateError) {
    log::warn!("update failed: {error}");
    state.set_error(error.to_string().into());
    state.set_phase(UpdatePhase::Failed);
}

fn set(weak: &slint::Weak<AppWindow>, phase: UpdatePhase) {
    if let Some(window) = weak.upgrade() {
        let state = window.global::<UpdateState>();
        state.set_error("".into());
        state.set_phase(phase);
    }
}

/// Opens a web page in the default browser.
pub(crate) fn open_url(url: &str) {
    #[cfg(windows)]
    let result = std::process::Command::new("explorer.exe").arg(url).spawn();
    #[cfg(not(windows))]
    let result = std::process::Command::new("xdg-open").arg(url).spawn();
    if let Err(e) = result {
        log::warn!("cannot open {url}: {e}");
    }
}
