//! The window has no native frame (`no-frame` in app.slint). This wires the
//! app's own title bar and resize edges to the real window: moves and edge
//! resizes are handed to the system, so Windows snapping keeps working.

use std::time::Duration;

use slint::ComponentHandle;
use slint::winit_030::{EventResult, WinitWindowAccessor, winit};

use crate::{AppWindow, ResizeEdge, WindowChrome};

/// Retries while waiting for the native window to exist.
const SETUP_ATTEMPTS: u32 = 20;
const SETUP_RETRY: Duration = Duration::from_millis(50);

/// Connects the title bar callbacks. Call before `show()`.
pub fn install(window: &AppWindow) {
    let chrome = window.global::<WindowChrome>();

    let weak = window.as_weak();
    chrome.on_drag(move || {
        if let Some(window) = weak.upgrade() {
            with_native(&window, |native| {
                if let Err(e) = native.drag_window() {
                    log::debug!("cannot start window move: {e}");
                }
            });
        }
    });

    let weak = window.as_weak();
    chrome.on_minimize(move || {
        if let Some(window) = weak.upgrade() {
            window.window().set_minimized(true);
        }
    });

    let weak = window.as_weak();
    chrome.on_toggle_maximize(move || {
        if let Some(window) = weak.upgrade() {
            let maximized = !window.window().is_maximized();
            window.window().set_maximized(maximized);
            window.global::<WindowChrome>().set_maximized(maximized);
        }
    });

    let weak = window.as_weak();
    chrome.on_close(move || {
        if let Some(window) = weak.upgrade()
            && let Err(e) = window.hide()
        {
            log::warn!("cannot close the window: {e}");
        }
        // Other windows (the desktop overlay) must not keep the app alive.
        let _ = slint::quit_event_loop();
    });

    let weak = window.as_weak();
    chrome.on_resize(move |edge| {
        if let Some(window) = weak.upgrade() {
            with_native(&window, |native| {
                if let Err(e) = native.drag_resize_window(direction(edge)) {
                    log::debug!("cannot start window resize: {e}");
                }
            });
        }
    });

    setup_when_ready(window, SETUP_ATTEMPTS);
}

/// Once the native window exists: track maximize/restore done outside the
/// title bar (Win+Up, snapping, double click) and, on Windows, give the
/// frameless window its shadow and rounded corners back.
fn setup_when_ready(window: &AppWindow, attempts_left: u32) {
    let weak = window.as_weak();
    slint::Timer::single_shot(SETUP_RETRY, move || {
        let Some(window) = weak.upgrade() else {
            return;
        };
        if !window.window().has_winit_window() {
            if attempts_left > 0 {
                setup_when_ready(&window, attempts_left - 1);
            } else {
                log::warn!("native window not ready; title bar extras skipped");
            }
            return;
        }

        with_native(&window, decorate);
        window
            .global::<WindowChrome>()
            .set_maximized(window.window().is_maximized());

        let weak = window.as_weak();
        window
            .window()
            .on_winit_window_event(move |slint_window, event| {
                if matches!(event, winit::event::WindowEvent::Resized(_))
                    && let Some(window) = weak.upgrade()
                {
                    let maximized = slint_window.is_maximized();
                    let chrome = window.global::<WindowChrome>();
                    if chrome.get_maximized() != maximized {
                        chrome.set_maximized(maximized);
                    }
                }
                EventResult::Propagate
            });
    });
}

fn with_native(window: &AppWindow, action: impl FnOnce(&winit::window::Window)) {
    if window.window().with_winit_window(action).is_none() {
        log::debug!("native window not available");
    }
}

#[cfg(windows)]
fn decorate(native: &winit::window::Window) {
    use winit::platform::windows::{CornerPreference, WindowExtWindows};
    native.set_undecorated_shadow(true);
    native.set_corner_preference(CornerPreference::Round);
}

#[cfg(not(windows))]
fn decorate(_native: &winit::window::Window) {}

fn direction(edge: ResizeEdge) -> winit::window::ResizeDirection {
    use winit::window::ResizeDirection as D;
    match edge {
        ResizeEdge::North => D::North,
        ResizeEdge::South => D::South,
        ResizeEdge::East => D::East,
        ResizeEdge::West => D::West,
        ResizeEdge::NorthEast => D::NorthEast,
        ResizeEdge::NorthWest => D::NorthWest,
        ResizeEdge::SouthEast => D::SouthEast,
        ResizeEdge::SouthWest => D::SouthWest,
    }
}
