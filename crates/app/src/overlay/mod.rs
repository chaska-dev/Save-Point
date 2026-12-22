//! Desktop overlay: a small frameless window above every other app that
//! shows the song playing. Its look is a skin (`overlay.slint` in the
//! overlays folder) compiled at run time, so users can make their own.
//!
//! Nothing here runs until the overlay is first shown, apart from the
//! global shortcut thread, which sleeps in `GetMessage`.

mod native;
mod preview;
mod shortcut;
mod skins;
mod sound;

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::Duration;

use music_core::Config;
use music_core::audio::levels::SoundLevels;
use music_core::config::{
    MAX_OVERLAY_SCALE, MIN_OVERLAY_OPACITY, MIN_OVERLAY_SCALE, OverlayCorner,
};
use slint::winit_030::{EventResult, WinitWindowAccessor, winit};
use slint::{ComponentHandle, Image, ModelRc, SharedString, Timer, TimerMode, VecModel};
use slint_interpreter::{ComponentDefinition, ComponentInstance, Value};

use crate::format::format_time;
use crate::{AppWindow, OverlayCorner as UiCorner, OverlayState, PlayerState};

use shortcut::Shortcut;
use sound::SoundFeed;

/// Folder next to the config file that holds the skins.
const OVERLAYS_DIR: &str = "overlays";
/// How often the song data is copied to the overlay while it is shown.
const FEED_INTERVAL: Duration = Duration::from_millis(250);
/// Distance from the screen edges in a corner, in logical pixels.
const CORNER_MARGIN: f32 = 16.0;
/// Waits after the last move of a drag before saving the position.
const SAVE_DELAY: Duration = Duration::from_millis(600);
/// Delay before restoring a visible overlay at start-up, so the main
/// window comes first.
const STARTUP_DELAY: Duration = Duration::from_millis(400);
/// Waits for the native window after `show()`.
const SETUP_ATTEMPTS: u32 = 40;
const SETUP_RETRY: Duration = Duration::from_millis(25);

pub struct Overlay {
    window: slint::Weak<AppWindow>,
    config: Rc<RefCell<Config>>,
    config_file: PathBuf,
    dir: PathBuf,
    /// The skin's window, created the first time the overlay is shown.
    instance: RefCell<Option<ComponentInstance>>,
    /// Its native handle once it exists (Windows).
    hwnd: Cell<*mut c_void>,
    shown: Cell<bool>,
    /// `show()` was called on the current window.
    created: Cell<bool>,
    feed: Timer,
    save: Timer,
    last: RefCell<Feed>,
    hotkey: RefCell<Option<native::Hotkey>>,
    /// Sound statistics, for skins that ask for them.
    sound: SoundFeed,
    /// A picture for Settings is being drawn.
    drawing: Cell<bool>,
    /// Zoom of the picture asked for while another one was being drawn.
    next_drawing: Cell<Option<f32>>,
    /// The chosen skin's own size, known once its picture is drawn.
    natural: Cell<Option<(f32, f32)>>,
    self_weak: RefCell<Weak<Self>>,
}

/// Values last sent to the skin, so only changes are pushed.
#[derive(Default, PartialEq)]
struct Feed {
    playing: bool,
    title: SharedString,
    artist: SharedString,
    album: SharedString,
    cover: Image,
    has_cover: bool,
    progress: f32,
    has_time: bool,
    elapsed: String,
    duration: String,
    remaining: String,
}

impl Overlay {
    /// Prepares the overlays folder, fills the Settings section and starts
    /// the shortcut. Shows the overlay if it was on last time.
    pub fn install(
        window: &AppWindow,
        config: Rc<RefCell<Config>>,
        config_file: PathBuf,
        levels: Arc<SoundLevels>,
    ) -> Rc<Self> {
        let dir = config_file
            .parent()
            .map(|parent| parent.join(OVERLAYS_DIR))
            .unwrap_or_else(|| PathBuf::from(OVERLAYS_DIR));
        if let Err(e) = skins::install(&dir) {
            log::warn!("cannot prepare the overlays folder: {e}");
        }
        let overlay = Rc::new(Self {
            window: window.as_weak(),
            config,
            config_file,
            dir,
            instance: RefCell::default(),
            hwnd: Cell::new(std::ptr::null_mut()),
            shown: Cell::new(false),
            created: Cell::new(false),
            feed: Timer::default(),
            save: Timer::default(),
            last: RefCell::default(),
            hotkey: RefCell::default(),
            sound: SoundFeed::new(levels),
            drawing: Cell::new(false),
            next_drawing: Cell::new(None),
            natural: Cell::new(None),
            self_weak: RefCell::default(),
        });
        *overlay.self_weak.borrow_mut() = Rc::downgrade(&overlay);
        overlay.fill_settings(window);
        overlay.wire(window);
        overlay.start_hotkey(window);

        if overlay.config.borrow().overlay.visible {
            let weak = Rc::downgrade(&overlay);
            Timer::single_shot(STARTUP_DELAY, move || {
                if let Some(overlay) = weak.upgrade() {
                    overlay.start_showing();
                }
            });
        }
        overlay
    }

    fn fill_settings(&self, window: &AppWindow) {
        let state = window.global::<OverlayState>();
        let config = self.config.borrow();
        let overlay = &config.overlay;
        state.set_visible(overlay.visible);
        state.set_skin(overlay.skin.as_str().into());
        state.set_opacity(overlay.opacity);
        state.set_scale(overlay.scale);
        state.set_corner(ui_corner(overlay.corner));
        state.set_click_through(overlay.click_through);
        let shortcut = Shortcut::parse(&overlay.shortcut);
        state.set_shortcut(shortcut.map(|s| s.to_string()).unwrap_or_default().into());
        drop(config);
        self.refresh_skin_list(window);
    }

    fn refresh_skin_list(&self, window: &AppWindow) {
        let names: Vec<SharedString> = skins::list(&self.dir)
            .into_iter()
            .map(SharedString::from)
            .collect();
        window
            .global::<OverlayState>()
            .set_skins(ModelRc::new(VecModel::from(names)));
    }

    fn wire(&self, window: &AppWindow) {
        let state = window.global::<OverlayState>();

        state.on_set_visible(self.with(|o, on: bool| o.set_visible(on)));
        state.on_set_skin(self.with(|o, name: SharedString| o.set_skin(&name)));
        state.on_set_opacity(self.with(|o, value: f32| o.apply_opacity(value)));
        state.on_commit_opacity(self.with(|o, value: f32| {
            let value = value.clamp(MIN_OVERLAY_OPACITY, 1.0);
            o.edit(|config| config.overlay.opacity = value);
            o.apply_opacity(value);
        }));
        state.on_set_scale(self.with(|o, value: f32| o.apply_scale(value)));
        state.on_commit_scale(self.with(|o, value: f32| {
            let value = value.clamp(MIN_OVERLAY_SCALE, MAX_OVERLAY_SCALE);
            o.edit(|config| config.overlay.scale = value);
            o.apply_scale(value);
        }));
        state.on_set_corner(self.with(|o, corner: UiCorner| o.set_corner(corner)));
        state.on_render_preview(self.with(|o, zoom: f32| o.draw_preview(zoom)));
        state.on_preview_done(self.with0(|o| o.preview_done()));
        let weak = self.self_weak.borrow().clone();
        state.on_set_position(move |x, y| {
            if let Some(overlay) = weak.upgrade() {
                overlay.set_position(x, y);
            }
        });
        state.on_set_click_through(self.with(|o, on: bool| o.set_click_through(on)));
        state.on_clear_shortcut(self.with0(|o| o.set_shortcut(None)));
        state.on_open_folder(self.with0(|o| open_folder(&o.dir)));
        state.on_reload(self.with0(|o| o.reload()));

        let weak = self.self_weak.borrow().clone();
        state.on_record_shortcut(move |text, ctrl, alt, shift, win| {
            let Some(shortcut) = Shortcut::from_press(&text, ctrl, alt, shift, win) else {
                return false;
            };
            if let Some(overlay) = weak.upgrade() {
                overlay.set_shortcut(Some(shortcut));
            }
            true
        });
    }

    /// A Settings callback that runs `action` on the overlay, if it still
    /// exists.
    fn with<A: 'static>(&self, action: impl Fn(&Self, A) + 'static) -> impl Fn(A) + 'static {
        let weak = self.self_weak.borrow().clone();
        move |arg| {
            if let Some(overlay) = weak.upgrade() {
                action(&overlay, arg);
            }
        }
    }

    fn with0(&self, action: impl Fn(&Self) + 'static) -> impl Fn() + 'static {
        let weak = self.self_weak.borrow().clone();
        move || {
            if let Some(overlay) = weak.upgrade() {
                action(&overlay);
            }
        }
    }

    fn start_hotkey(&self, window: &AppWindow) {
        let pressed = window.as_weak();
        let result = window.as_weak();
        let hotkey = native::Hotkey::start(
            move || {
                let _ = pressed.upgrade_in_event_loop(|window| {
                    let state = window.global::<OverlayState>();
                    state.invoke_set_visible(!state.get_visible());
                });
            },
            move |accepted| {
                let _ = result.upgrade_in_event_loop(move |window| {
                    window
                        .global::<OverlayState>()
                        .set_shortcut_taken(!accepted);
                });
            },
        );
        if let Some(hotkey) = &hotkey {
            hotkey.set(Shortcut::parse(&self.config.borrow().overlay.shortcut));
        }
        *self.hotkey.borrow_mut() = hotkey;
    }

    // --- Settings actions ---------------------------------------------

    fn edit(&self, change: impl FnOnce(&mut Config)) {
        let mut config = self.config.borrow_mut();
        change(&mut config);
        if let Err(e) = config.save(&self.config_file) {
            log::warn!("cannot save config: {e}");
        }
    }

    fn state(&self, action: impl FnOnce(OverlayState<'_>)) {
        if let Some(window) = self.window.upgrade() {
            action(window.global::<OverlayState>());
        }
    }

    fn set_visible(&self, on: bool) {
        self.edit(|config| config.overlay.visible = on);
        self.state(|state| state.set_visible(on));
        if on {
            self.start_showing();
        } else {
            // Drop the skin, not just its window: a hidden skin keeps its
            // pictures in memory and its own timers running (it still
            // thinks a song plays, since nothing feeds it any more).
            self.feed.stop();
            self.release();
        }
    }

    fn set_skin(&self, name: &str) {
        self.edit(|config| config.overlay.skin = name.to_owned());
        self.state(|state| state.set_skin(name.into()));
        self.rebuild();
    }

    fn reload(&self) {
        if let Some(window) = self.window.upgrade() {
            self.refresh_skin_list(&window);
            let state = window.global::<OverlayState>();
            state.set_revision(state.get_revision().wrapping_add(1));
        }
        self.rebuild();
    }

    fn set_corner(&self, corner: UiCorner) {
        let corner = config_corner(corner);
        self.edit(|config| config.overlay.corner = corner);
        self.state(|state| state.set_corner(ui_corner(corner)));
        self.place();
    }

    /// Moves the overlay to this place of the main screen (0 to 1).
    fn set_position(&self, x: f32, y: f32) {
        let Some((left, top, room_x, room_y)) = self.room() else {
            return;
        };
        let at = |start: i32, room: i32, part: f32| {
            start + (room as f32 * part.clamp(0.0, 1.0)).round() as i32
        };
        let position = [at(left, room_x, x), at(top, room_y, y)];
        self.edit(|config| {
            config.overlay.corner = OverlayCorner::Custom;
            config.overlay.position = Some(position);
        });
        self.state(|state| state.set_corner(UiCorner::Custom));
        self.show_position();
        self.place();
    }

    /// Where the overlay can be on the main screen: the first corner and
    /// the distance it can travel from there, in physical pixels.
    fn room(&self) -> Option<(i32, i32, i32, i32)> {
        let area = native::primary_work_area()?;
        let screen = self
            .window
            .upgrade()
            .map_or(1.0, |window| window.window().scale_factor());
        let shown = match self.instance.borrow().as_ref() {
            Some(instance) if self.created.get() => Some(instance.window().size()),
            _ => None,
        };
        let (width, height) = match (shown, self.natural.get()) {
            (Some(size), _) => (size.width as i32, size.height as i32),
            (None, Some((width, height))) => {
                let scale = screen * self.config.borrow().overlay.scale;
                (
                    (width * scale).round() as i32,
                    (height * scale).round() as i32,
                )
            }
            (None, None) => return None,
        };
        let margin = (CORNER_MARGIN * screen).round() as i32;
        Some((
            area.left + margin,
            area.top + margin,
            (area.right - area.left - 2 * margin - width).max(1),
            (area.bottom - area.top - 2 * margin - height).max(1),
        ))
    }

    /// Tells Settings where a dragged overlay is.
    fn show_position(&self) {
        let (corner, position) = {
            let config = self.config.borrow();
            (config.overlay.corner, config.overlay.position)
        };
        if corner != OverlayCorner::Custom {
            return;
        }
        if let (Some([x, y]), Some((left, top, room_x, room_y))) = (position, self.room()) {
            let part = |at: i32, start: i32, room: i32| {
                ((at - start) as f32 / room as f32).clamp(0.0, 1.0)
            };
            self.state(|state| {
                state.set_position_x(part(x, left, room_x));
                state.set_position_y(part(y, top, room_y));
            });
        }
    }

    // --- The picture in Settings --------------------------------------

    /// Draws the chosen skin for Settings. One at a time: while a picture
    /// is on its way, only the latest request is remembered.
    fn draw_preview(&self, zoom: f32) {
        if !zoom.is_finite() || zoom <= 0.0 {
            return;
        }
        if self.drawing.get() {
            self.next_drawing.set(Some(zoom));
            return;
        }
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let player = window.global::<PlayerState>();
        let song = player.get_has_track().then(|| preview::Song {
            title: player.get_title().into(),
            artist: player.get_artist().into(),
            album: player.get_album().into(),
            cover: player
                .get_has_cover()
                .then(|| player.get_cover().to_rgba8())
                .flatten(),
        });
        let request = preview::Request {
            dir: self.dir.clone(),
            skin: self.config.borrow().overlay.skin.clone(),
            scale: zoom * window.window().scale_factor(),
            song,
        };
        let weak = window.as_weak();
        let started = preview::start(request, move |outcome| {
            let _ = weak.upgrade_in_event_loop(move |window| {
                let state = window.global::<OverlayState>();
                state.set_skin_error(outcome.error.into());
                if let Some(picture) = outcome.picture {
                    state.set_preview(Image::from_rgba8_premultiplied(picture.pixels));
                    state.set_preview_width(picture.width);
                    state.set_preview_height(picture.height);
                }
                state.invoke_preview_done();
            });
        });
        match started {
            Ok(()) => self.drawing.set(true),
            Err(e) => log::warn!("cannot draw the skin preview: {e}"),
        }
    }

    fn preview_done(&self) {
        self.drawing.set(false);
        self.state(|state| {
            let size = (state.get_preview_width(), state.get_preview_height());
            self.natural
                .set((size.0 > 0.0 && size.1 > 0.0).then_some(size));
        });
        self.show_position();
        if let Some(zoom) = self.next_drawing.take() {
            self.draw_preview(zoom);
        }
    }

    fn set_click_through(&self, on: bool) {
        self.edit(|config| config.overlay.click_through = on);
        self.state(|state| state.set_click_through(on));
        self.apply_click_through();
    }

    fn set_shortcut(&self, shortcut: Option<Shortcut>) {
        let text = shortcut.map(|s| s.to_string()).unwrap_or_default();
        self.edit(|config| config.overlay.shortcut = text.clone());
        self.state(|state| {
            state.set_shortcut(text.as_str().into());
            state.set_shortcut_taken(false);
        });
        if let Some(hotkey) = self.hotkey.borrow().as_ref() {
            hotkey.set(shortcut);
        }
    }

    // --- The overlay window -------------------------------------------

    /// Creates the skin's window if needed and starts feeding it; it
    /// appears as soon as a song is loaded.
    fn start_showing(&self) {
        if self.instance.borrow().is_none() && !self.build() {
            return;
        }
        self.tick();
        if !self.feed.running() {
            let weak = self.self_weak.borrow().clone();
            self.feed
                .start(TimerMode::Repeated, FEED_INTERVAL, move || {
                    if let Some(overlay) = weak.upgrade() {
                        overlay.tick();
                    }
                });
        }
    }

    /// Closes the skin's window and frees the skin: its compiled tree,
    /// pictures and timers. The next show compiles it again.
    fn release(&self) {
        self.sound.stop(None);
        // Taken out first so the borrow ends before the instance drops.
        let instance = self.instance.borrow_mut().take();
        if let Some(instance) = instance
            && let Err(e) = instance.hide()
        {
            log::debug!("cannot close the overlay window: {e}");
        }
        self.hwnd.set(std::ptr::null_mut());
        self.shown.set(false);
        self.created.set(false);
        *self.last.borrow_mut() = Feed::default();
    }

    /// Drops the current window and builds the chosen skin again.
    fn rebuild(&self) {
        self.release();
        if self.config.borrow().overlay.visible {
            self.start_showing();
        }
    }

    /// Compiles the chosen skin, or the default one from inside the
    /// program when it has errors. Returns false if nothing could be built.
    fn build(&self) -> bool {
        let skin = self.config.borrow().overlay.skin.clone();
        let definition = match skins::compile(&self.dir, &skin) {
            Ok(definition) => {
                self.state(|state| state.set_skin_error(SharedString::default()));
                definition
            }
            Err(error) => {
                log::warn!("overlay skin {skin} failed to load:\n{error}");
                self.state(|state| state.set_skin_error(error.into()));
                match skins::compile_builtin(&self.dir, skins::BUNDLED[0].0) {
                    Ok(definition) => definition,
                    Err(e) => {
                        log::error!("bundled overlay skin failed to load: {e}");
                        return false;
                    }
                }
            }
        };
        self.create(&definition)
    }

    fn create(&self, definition: &ComponentDefinition) -> bool {
        let instance = match definition.create() {
            Ok(instance) => instance,
            Err(e) => {
                log::warn!("cannot create the overlay window: {e}");
                return false;
            }
        };
        let weak = self.self_weak.borrow().clone();
        let result = instance.set_callback("drag", move |_| {
            if let Some(overlay) = weak.upgrade() {
                overlay.drag();
            }
            Value::Void
        });
        if let Err(e) = result {
            log::warn!("overlay drag unavailable: {e}");
        }
        let weak = self.self_weak.borrow().clone();
        instance.window().on_winit_window_event(move |_, event| {
            match event {
                winit::event::WindowEvent::Moved(position) => {
                    if let Some(overlay) = weak.upgrade() {
                        overlay.moved(position.x, position.y);
                    }
                }
                // The screen's scale changed (another monitor, new DPI):
                // Slint takes it as is, then the chosen size goes back on.
                winit::event::WindowEvent::ScaleFactorChanged { .. } => {
                    let weak = weak.clone();
                    Timer::single_shot(Duration::ZERO, move || {
                        if let Some(overlay) = weak.upgrade() {
                            let scale = overlay.config.borrow().overlay.scale;
                            overlay.apply_scale(scale);
                        }
                    });
                }
                _ => {}
            }
            EventResult::Propagate
        });
        self.sound.start_skin(&instance);
        *self.instance.borrow_mut() = Some(instance);
        let opacity = self.config.borrow().overlay.opacity;
        self.apply_opacity(opacity);
        self.set_property(
            "movable",
            Value::Bool(!self.config.borrow().overlay.click_through),
        );
        true
    }

    /// Copies the song to the skin and shows or hides the window with it.
    fn tick(&self) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let player = window.global::<PlayerState>();
        if !player.get_has_track() {
            self.sync_sound(false);
            self.hide_window();
            return;
        }
        let position = player.get_position();
        let length = player.get_duration();
        let has_time = length > 0.0;
        let next = Feed {
            playing: player.get_playing(),
            title: player.get_title(),
            artist: player.get_artist(),
            album: player.get_album(),
            cover: player.get_cover(),
            has_cover: player.get_has_cover(),
            progress: if has_time {
                (position / length).clamp(0.0, 1.0)
            } else {
                0.0
            },
            has_time,
            elapsed: format_time(f64::from(position)),
            duration: format_time(f64::from(length)),
            remaining: format!("-{}", format_time(f64::from((length - position).max(0.0)))),
        };
        let playing = next.playing;
        self.push(next);
        self.show_window();
        self.sync_sound(playing);
    }

    /// Sound statistics run only for a skin that asks, while a song plays.
    fn sync_sound(&self, playing: bool) {
        let instance = self.instance.borrow();
        let Some(instance) = instance.as_ref() else {
            return;
        };
        let weak = self.self_weak.borrow().clone();
        self.sound
            .sync(instance, playing && self.shown.get(), move || {
                if let Some(overlay) = weak.upgrade()
                    && let Some(instance) = overlay.instance.borrow().as_ref()
                {
                    overlay.sound.tick(instance);
                }
            });
    }

    fn push(&self, next: Feed) {
        let mut last = self.last.borrow_mut();
        let instance = self.instance.borrow();
        let Some(instance) = instance.as_ref() else {
            return;
        };
        let set = |name: &str, value: Value| {
            if let Err(e) = instance.set_global_property(skins::GLOBAL, name, value) {
                log::debug!("overlay property {name}: {e}");
            }
        };
        // The first push after a (re)build sends everything: the skin
        // starts from its sample values.
        let fresh = last.title.is_empty();
        if fresh {
            set("has-track", Value::Bool(true));
        }
        if fresh || next.playing != last.playing {
            set("playing", Value::Bool(next.playing));
        }
        if fresh || next.title != last.title {
            set("title", Value::String(next.title.clone()));
        }
        if fresh || next.artist != last.artist {
            set("artist", Value::String(next.artist.clone()));
        }
        if fresh || next.album != last.album {
            set("album", Value::String(next.album.clone()));
        }
        if fresh || next.cover != last.cover {
            set("cover", Value::Image(next.cover.clone()));
        }
        if fresh || next.has_cover != last.has_cover {
            set("has-cover", Value::Bool(next.has_cover));
        }
        if fresh || next.has_time != last.has_time {
            set("has-time", Value::Bool(next.has_time));
        }
        if fresh || (next.progress - last.progress).abs() > f32::EPSILON {
            set("progress", Value::Number(f64::from(next.progress)));
        }
        if fresh || next.elapsed != last.elapsed {
            set("elapsed", Value::String(next.elapsed.as_str().into()));
        }
        if fresh || next.duration != last.duration {
            set("duration", Value::String(next.duration.as_str().into()));
        }
        if fresh || next.remaining != last.remaining {
            set("remaining", Value::String(next.remaining.as_str().into()));
        }
        *last = next;
    }

    fn show_window(&self) {
        if self.shown.get() {
            return;
        }
        let instance = self.instance.borrow();
        let Some(instance) = instance.as_ref() else {
            return;
        };
        self.shown.set(true);
        if !self.created.get() {
            // Creating the window activates it: the focus goes back to
            // whatever had it (a game, a call) once the window exists.
            let front = native::foreground();
            if let Err(e) = instance.show() {
                log::warn!("cannot show the overlay: {e}");
                self.shown.set(false);
                return;
            }
            self.created.set(true);
            self.finish_setup(front, SETUP_ATTEMPTS);
            return;
        }
        if cfg!(windows) {
            if !self.hwnd.get().is_null() {
                native::set_shown(self.hwnd.get(), true);
            }
        } else if let Err(e) = instance.show() {
            log::warn!("cannot show the overlay: {e}");
        }
    }

    /// The native window appears a moment after `show()`: once it exists,
    /// style it, put it in place and give the focus back.
    fn finish_setup(&self, front: *mut c_void, attempts_left: u32) {
        let weak = self.self_weak.borrow().clone();
        Timer::single_shot(SETUP_RETRY, move || {
            let Some(overlay) = weak.upgrade() else {
                return;
            };
            let handle = overlay
                .instance
                .borrow()
                .as_ref()
                .and_then(|instance| native_handle(instance.window()));
            match handle {
                Some(hwnd) => {
                    overlay.hwnd.set(hwnd);
                    native::style_overlay(hwnd);
                    // Hide and show again so the taskbar drops its button.
                    native::set_shown(hwnd, false);
                    native::set_shown(hwnd, overlay.shown.get());
                    native::restore_foreground(front);
                    overlay.apply_click_through();
                    overlay.apply_saved_scale();
                }
                None if attempts_left > 0 && cfg!(windows) => {
                    overlay.finish_setup(front, attempts_left - 1);
                }
                None => {
                    overlay.apply_click_through();
                    overlay.apply_saved_scale();
                }
            }
        });
    }

    fn hide_window(&self) {
        if !self.shown.get() {
            return;
        }
        self.shown.set(false);
        if cfg!(windows) {
            if !self.hwnd.get().is_null() {
                native::set_shown(self.hwnd.get(), false);
            }
        } else if let Some(instance) = self.instance.borrow().as_ref()
            && let Err(e) = instance.hide()
        {
            log::warn!("cannot hide the overlay: {e}");
        }
    }

    fn set_property(&self, name: &str, value: Value) {
        if let Some(instance) = self.instance.borrow().as_ref()
            && let Err(e) = instance.set_property(name, value)
        {
            log::debug!("overlay property {name}: {e}");
        }
    }

    fn apply_opacity(&self, value: f32) {
        let value = value.clamp(MIN_OVERLAY_OPACITY, 1.0);
        self.set_property("skin-opacity", Value::Number(f64::from(value)));
    }

    fn apply_click_through(&self) {
        let on = self.config.borrow().overlay.click_through;
        self.set_property("movable", Value::Bool(!on));
        let hwnd = self.hwnd.get();
        if cfg!(windows) {
            if !hwnd.is_null() {
                native::set_click_through(hwnd, on);
            }
        } else if let Some(instance) = self.instance.borrow().as_ref() {
            instance.window().with_winit_window(|native| {
                if let Err(e) = native.set_cursor_hittest(!on) {
                    log::debug!("cannot set click-through: {e}");
                }
            });
        }
    }

    fn apply_saved_scale(&self) {
        let scale = self.config.borrow().overlay.scale;
        self.apply_scale(scale);
    }

    /// Makes the whole overlay bigger or smaller. The window draws at its
    /// own scale factor, the screen's times the chosen size, so every skin
    /// grows as it is and stays sharp. Then it goes back in place: the
    /// same corner, or the same top-left corner when it was dragged.
    fn apply_scale(&self, value: f32) {
        let value = value.clamp(MIN_OVERLAY_SCALE, MAX_OVERLAY_SCALE);
        let size = {
            let instance = self.instance.borrow();
            let Some(instance) = instance.as_ref() else {
                return;
            };
            let window = instance.window();
            let Some(screen) = window.with_winit_window(|native| native.scale_factor() as f32)
            else {
                return;
            };
            let current = window.scale_factor();
            let target = screen * value;
            if (target - current).abs() < 0.001 {
                window.size()
            } else {
                let length = |name: &str| match instance.get_property(name) {
                    Ok(Value::Number(n)) if n > 0.0 => Some(n as f32),
                    _ => None,
                };
                // The skin's own size times the new factor, rounded the way
                // Slint rounds the window's bounds, so both agree.
                let natural = match (length("natural-width"), length("natural-height")) {
                    (Some(w), Some(h)) => slint::LogicalSize::new(w, h),
                    _ => window.size().to_logical(current),
                };
                let size = slint::PhysicalSize::new(
                    (natural.width * target).round() as u32,
                    (natural.height * target).round() as u32,
                );
                window.dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged {
                    scale_factor: target,
                });
                // Until Windows resizes the window, the next frame is drawn
                // into the old buffer: the window item must fit it at the
                // new factor, or the software renderer panics.
                window.dispatch_event(slint::platform::WindowEvent::Resized {
                    size: window.size().to_logical(target),
                });
                // The skin's fixed size bounds the window too: Slint updates
                // those bounds a moment later and Windows settles on them.
                window.set_size(size);
                size
            }
        };
        self.place_sized(size);
    }

    /// Puts the overlay in its corner, or where it was dragged to.
    fn place(&self) {
        let size = match self.instance.borrow().as_ref() {
            Some(instance) => instance.window().size(),
            None => return,
        };
        self.place_sized(size);
    }

    /// Same as `place` for a window of `size`, which may still be on its
    /// way.
    fn place_sized(&self, size: slint::PhysicalSize) {
        let instance = self.instance.borrow();
        let Some(instance) = instance.as_ref() else {
            return;
        };
        let window = instance.window();
        let (corner, position) = {
            let config = self.config.borrow();
            (config.overlay.corner, config.overlay.position)
        };
        if corner == OverlayCorner::Custom
            && let Some([x, y]) = position
            && native::on_screen(x, y)
        {
            window.set_position(slint::PhysicalPosition::new(x, y));
            return;
        }
        let Some(area) = native::primary_work_area() else {
            return;
        };
        let corner = if corner == OverlayCorner::Custom {
            OverlayCorner::default()
        } else {
            corner
        };
        // The margin follows the screen, not the overlay's size.
        let screen = window
            .with_winit_window(|native| native.scale_factor() as f32)
            .unwrap_or_else(|| window.scale_factor());
        let margin = (CORNER_MARGIN * screen).round() as i32;
        let (width, height) = (size.width as i32, size.height as i32);
        let left = matches!(corner, OverlayCorner::TopLeft | OverlayCorner::BottomLeft);
        let top = matches!(corner, OverlayCorner::TopLeft | OverlayCorner::TopRight);
        let x = if left {
            area.left + margin
        } else {
            area.right - margin - width
        };
        let y = if top {
            area.top + margin
        } else {
            area.bottom - margin - height
        };
        window.set_position(slint::PhysicalPosition::new(x, y));
    }

    /// A press on the skin: from now on the overlay stays where the user
    /// leaves it.
    fn drag(&self) {
        if self.config.borrow().overlay.click_through {
            return;
        }
        if self.config.borrow().overlay.corner != OverlayCorner::Custom {
            self.config.borrow_mut().overlay.corner = OverlayCorner::Custom;
            self.state(|state| state.set_corner(UiCorner::Custom));
        }
        if let Some(instance) = self.instance.borrow().as_ref() {
            instance.window().with_winit_window(|native| {
                if let Err(e) = native.drag_window() {
                    log::debug!("cannot start overlay move: {e}");
                }
            });
        }
    }

    fn moved(&self, x: i32, y: i32) {
        if self.config.borrow().overlay.corner != OverlayCorner::Custom {
            return;
        }
        self.config.borrow_mut().overlay.position = Some([x, y]);
        self.show_position();
        let weak = self.self_weak.borrow().clone();
        self.save.start(TimerMode::SingleShot, SAVE_DELAY, move || {
            if let Some(overlay) = weak.upgrade() {
                overlay.edit(|_| {});
            }
        });
    }
}

impl Drop for Overlay {
    fn drop(&mut self) {
        // Stops the shortcut thread before the event loop is gone.
        self.hotkey.get_mut().take();
    }
}

fn ui_corner(corner: OverlayCorner) -> UiCorner {
    match corner {
        OverlayCorner::TopLeft => UiCorner::TopLeft,
        OverlayCorner::TopRight => UiCorner::TopRight,
        OverlayCorner::BottomLeft => UiCorner::BottomLeft,
        OverlayCorner::BottomRight => UiCorner::BottomRight,
        OverlayCorner::Custom => UiCorner::Custom,
    }
}

fn config_corner(corner: UiCorner) -> OverlayCorner {
    match corner {
        UiCorner::TopLeft => OverlayCorner::TopLeft,
        UiCorner::TopRight => OverlayCorner::TopRight,
        UiCorner::BottomLeft => OverlayCorner::BottomLeft,
        UiCorner::BottomRight => OverlayCorner::BottomRight,
        UiCorner::Custom => OverlayCorner::Custom,
    }
}

fn open_folder(dir: &std::path::Path) {
    #[cfg(windows)]
    let result = std::process::Command::new("explorer.exe").arg(dir).spawn();
    #[cfg(not(windows))]
    let result = std::process::Command::new("xdg-open").arg(dir).spawn();
    if let Err(e) = result {
        log::warn!("cannot open {}: {e}", dir.display());
    }
}

#[cfg(windows)]
fn native_handle(window: &slint::Window) -> Option<*mut c_void> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let handle = window.window_handle();
    match handle.window_handle().map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Win32(win32)) => Some(win32.hwnd.get() as *mut c_void),
        _ => None,
    }
}

#[cfg(not(windows))]
fn native_handle(_window: &slint::Window) -> Option<*mut c_void> {
    None
}
