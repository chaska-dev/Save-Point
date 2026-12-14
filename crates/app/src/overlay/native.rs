//! The Windows side of the overlay: the global shortcut, a window that
//! stays out of the taskbar and never takes focus, and the screen's work
//! area. On other systems the shortcut is unavailable and the overlay is a
//! plain always-on-top window.

use super::shortcut::Shortcut;

/// A rectangle in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Area {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

#[cfg(windows)]
pub use windows_impl::*;

#[cfg(not(windows))]
pub use other_impl::*;

#[cfg(windows)]
mod windows_impl {
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc;
    use std::thread::JoinHandle;

    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MONITOR_DEFAULTTONULL, MONITOR_DEFAULTTOPRIMARY, MONITORINFO,
        MonitorFromPoint,
    };
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey,
    };
    use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GWL_EXSTYLE, GetForegroundWindow, GetMessageW, GetWindowLongPtrW, HWND_TOPMOST, LWA_ALPHA,
        MA_NOACTIVATE, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW, STYLESTRUCT, SW_HIDE,
        SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetForegroundWindow,
        SetLayeredWindowAttributes, SetWindowLongPtrW, SetWindowPos, ShowWindow, WM_APP, WM_HOTKEY,
        WM_MOUSEACTIVATE, WM_NCDESTROY, WM_QUIT, WM_STYLECHANGING, WM_USER, WS_EX_APPWINDOW,
        WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
    };

    use super::{Area, Shortcut};

    /// Id of the one hotkey this app registers.
    const HOTKEY_ID: i32 = 1;
    /// Asks the hotkey thread to register `lParam` (virtual key, 0 for
    /// none) with the `wParam` modifiers.
    const WM_SET_HOTKEY: u32 = WM_APP + 1;

    /// A thread that owns the global shortcut: Windows delivers `WM_HOTKEY`
    /// to the thread that registered it, so it gets its own message loop.
    pub struct Hotkey {
        thread_id: u32,
        thread: Option<JoinHandle<()>>,
    }

    impl Hotkey {
        /// Starts the thread. `pressed` runs on it when the shortcut is
        /// pressed; `registered` after each `set`, with whether Windows
        /// accepted the shortcut (false: another app holds it).
        pub fn start(
            pressed: impl Fn() + Send + 'static,
            registered: impl Fn(bool) + Send + 'static,
        ) -> Option<Self> {
            let (sender, receiver) = mpsc::channel();
            let thread = std::thread::Builder::new()
                .name("overlay-hotkey".into())
                .spawn(move || run(&sender, pressed, registered))
                .ok()?;
            let thread_id = receiver.recv().ok()?;
            Some(Self {
                thread_id,
                thread: Some(thread),
            })
        }

        /// Replaces the registered shortcut (`None` removes it).
        pub fn set(&self, shortcut: Option<Shortcut>) {
            let (modifiers, key) = shortcut.map_or((0, 0), |s| (s.modifiers(), s.virtual_key()));
            // SAFETY: plain message post to a thread this struct owns.
            let posted = unsafe {
                PostThreadMessageW(
                    self.thread_id,
                    WM_SET_HOTKEY,
                    modifiers as usize,
                    key as isize,
                )
            };
            if posted == 0 {
                log::warn!("cannot reach the shortcut thread");
            }
        }
    }

    impl Drop for Hotkey {
        fn drop(&mut self) {
            // SAFETY: as in `set`.
            unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, 0, 0) };
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
    }

    fn run(started: &mpsc::Sender<u32>, pressed: impl Fn(), registered: impl Fn(bool)) {
        // SAFETY: Win32 message loop on this thread's own queue; `MSG` is
        // plain data that the calls fill in.
        unsafe {
            let mut msg: MSG = std::mem::zeroed();
            // Creates the message queue before anyone posts to it.
            PeekMessageW(
                &mut msg,
                std::ptr::null_mut(),
                WM_USER,
                WM_USER,
                PM_NOREMOVE,
            );
            if started.send(GetCurrentThreadId()).is_err() {
                return;
            }
            let mut active = false;
            while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                match msg.message {
                    WM_HOTKEY if msg.wParam == HOTKEY_ID as usize => pressed(),
                    WM_SET_HOTKEY => {
                        if active {
                            UnregisterHotKey(std::ptr::null_mut(), HOTKEY_ID);
                            active = false;
                        }
                        let key = msg.lParam as u32;
                        if key == 0 {
                            registered(true);
                        } else {
                            let modifiers = msg.wParam as u32 | MOD_NOREPEAT;
                            active =
                                RegisterHotKey(std::ptr::null_mut(), HOTKEY_ID, modifiers, key)
                                    != 0;
                            registered(active);
                        }
                    }
                    _ => {}
                }
            }
            if active {
                UnregisterHotKey(std::ptr::null_mut(), HOTKEY_ID);
            }
        }
    }

    /// Whether clicks should go through the overlay. One overlay per app,
    /// so a single flag read by the window procedure below.
    static CLICK_THROUGH: AtomicBool = AtomicBool::new(false);
    const SUBCLASS_ID: usize = 0x5350_4f56; // "SPOV"

    /// Keeps the overlay out of the taskbar and Alt+Tab, and stops clicks
    /// from taking the focus away from the app in front (a game, a call).
    ///
    /// winit rewrites the extended style whenever the window's state
    /// changes, so the window procedure is subclassed to correct every
    /// style change rather than setting the bits once.
    pub fn style_overlay(hwnd: *mut c_void) {
        let hwnd = hwnd as HWND;
        // SAFETY: `hwnd` is the overlay's live window, owned by this
        // thread; the subclass removes itself when the window goes away.
        unsafe {
            SetWindowSubclass(hwnd, Some(overlay_proc), SUBCLASS_ID, 0);
            refresh_style(hwnd);
        }
    }

    /// Lets clicks go through the overlay to the window underneath.
    pub fn set_click_through(hwnd: *mut c_void, on: bool) {
        CLICK_THROUGH.store(on, Ordering::Relaxed);
        // SAFETY: as in `style_overlay`.
        unsafe { refresh_style(hwnd as HWND) };
    }

    /// Writes the current style back; the subclass fixes it on the way.
    unsafe fn refresh_style(hwnd: HWND) {
        // SAFETY: the caller passes a live window.
        unsafe {
            let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, overlay_ex_style(style as u32) as isize);
            if CLICK_THROUGH.load(Ordering::Relaxed) {
                // A layered window stays invisible until it has an opacity.
                SetLayeredWindowAttributes(hwnd, 0, 255, LWA_ALPHA);
            }
        }
    }

    fn overlay_ex_style(style: u32) -> u32 {
        let through = WS_EX_LAYERED | WS_EX_TRANSPARENT;
        let style = (style | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE) & !WS_EX_APPWINDOW;
        if CLICK_THROUGH.load(Ordering::Relaxed) {
            style | through
        } else {
            style & !through
        }
    }

    unsafe extern "system" fn overlay_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        _id: usize,
        _data: usize,
    ) -> LRESULT {
        // SAFETY: called by Windows with valid message arguments; for
        // WM_STYLECHANGING `lparam` points to a STYLESTRUCT.
        unsafe {
            match msg {
                WM_STYLECHANGING if wparam as i32 == GWL_EXSTYLE => {
                    let change = &mut *(lparam as *mut STYLESTRUCT);
                    change.styleNew = overlay_ex_style(change.styleNew);
                }
                WM_MOUSEACTIVATE => return MA_NOACTIVATE as LRESULT,
                WM_NCDESTROY => {
                    RemoveWindowSubclass(hwnd, Some(overlay_proc), SUBCLASS_ID);
                }
                _ => {}
            }
            DefSubclassProc(hwnd, msg, wparam, lparam)
        }
    }

    /// Shows the overlay without activating it, back on top of other
    /// always-on-top windows, or hides it.
    pub fn set_shown(hwnd: *mut c_void, shown: bool) {
        let hwnd = hwnd as HWND;
        // SAFETY: as in `style_overlay`.
        unsafe {
            if shown {
                ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                SetWindowPos(
                    hwnd,
                    HWND_TOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            } else {
                ShowWindow(hwnd, SW_HIDE);
            }
        }
    }

    /// The window in front, to give the focus back after the overlay's
    /// window is first created (creating a window activates it).
    pub fn foreground() -> *mut c_void {
        // SAFETY: no arguments.
        unsafe { GetForegroundWindow() }
    }

    pub fn restore_foreground(hwnd: *mut c_void) {
        if !hwnd.is_null() {
            // SAFETY: Windows checks the handle; a stale one is ignored.
            unsafe { SetForegroundWindow(hwnd as HWND) };
        }
    }

    /// The primary screen minus the taskbar.
    pub fn primary_work_area() -> Option<Area> {
        monitor_work_area(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY)
    }

    /// Whether the point lies on any connected screen.
    pub fn on_screen(x: i32, y: i32) -> bool {
        monitor_work_area(POINT { x, y }, MONITOR_DEFAULTTONULL).is_some()
    }

    fn monitor_work_area(point: POINT, fallback: u32) -> Option<Area> {
        // SAFETY: plain queries; `info` is sized as the API requires.
        unsafe {
            let monitor = MonitorFromPoint(point, fallback);
            if monitor.is_null() {
                return None;
            }
            let mut info: MONITORINFO = std::mem::zeroed();
            info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
            if GetMonitorInfoW(monitor, &mut info) == 0 {
                return None;
            }
            let r = info.rcWork;
            Some(Area {
                left: r.left,
                top: r.top,
                right: r.right,
                bottom: r.bottom,
            })
        }
    }
}

#[cfg(not(windows))]
mod other_impl {
    use std::ffi::c_void;

    use super::{Area, Shortcut};

    /// Global shortcuts are only wired up on Windows.
    pub struct Hotkey;

    impl Hotkey {
        pub fn start(
            _pressed: impl Fn() + Send + 'static,
            _registered: impl Fn(bool) + Send + 'static,
        ) -> Option<Self> {
            None
        }

        pub fn set(&self, _shortcut: Option<Shortcut>) {}
    }

    pub fn style_overlay(_hwnd: *mut c_void) {}
    pub fn set_click_through(_hwnd: *mut c_void, _on: bool) {}
    pub fn set_shown(_hwnd: *mut c_void, _shown: bool) {}
    pub fn foreground() -> *mut c_void {
        std::ptr::null_mut()
    }
    pub fn restore_foreground(_hwnd: *mut c_void) {}
    pub fn primary_work_area() -> Option<Area> {
        None
    }
    pub fn on_screen(_x: i32, _y: i32) -> bool {
        true
    }
}
