//! Desktop overlay: a small frameless window above every other app that
//! shows the song playing. Its look is a skin (`overlay.slint` in the
//! overlays folder) compiled at run time, so users can make their own.
//!
//! Nothing here runs until the overlay is first shown, apart from the
//! global shortcut thread, which sleeps in `GetMessage`.

#[cfg(windows)]
mod html;
#[cfg(not(windows))]
#[path = "html_none.rs"]
mod html;
mod import;
mod native;
mod preview;
mod shortcut;
mod skins;
mod sound;

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::{Duration, Instant};

use music_core::Config;
use music_core::audio::levels::SoundLevels;
use music_core::config::{
    MAX_OVERLAY_SCALE, MIN_OVERLAY_OPACITY, MIN_OVERLAY_SCALE, OverlayCorner,
};
use slint::winit_030::{EventResult, WinitWindowAccessor, winit};
use slint::{ComponentHandle, Image, ModelRc, SharedString, Timer, TimerMode, VecModel};
use slint_interpreter::{ComponentDefinition, ComponentInstance, Value};

use crate::format::format_time;
use crate::i18n::{tr, trf};
use crate::{AppWindow, OverlayCorner as UiCorner, OverlayState, PlayerState};

use shortcut::Shortcut;
use sound::{SoundFeed, SoundTarget};

/// Folder next to the config file that holds the skins.
const OVERLAYS_DIR: &str = "overlays";
/// Folder in the cache for the web engine's own files.
const ENGINE_DIR: &str = "webview";
/// Pictures of HTML skins, inside the cache folder.
const PICTURES_DIR: &str = "skin-pictures";
const UNFINISHED_PICTURE: &str = "unfinished.tmp";
/// From a page being loaded to its picture: pages often fade in.
const PICTURE_DELAY: Duration = Duration::from_millis(1500);
/// Where to get WebView2 on a computer without it.
const WEBVIEW_URL: &str = "https://developer.microsoft.com/microsoft-edge/webview2/#download";
/// How often the song data is copied to the overlay while it is shown.
const FEED_INTERVAL: Duration = Duration::from_millis(250);
/// Distance from the screen edges in a corner, in logical pixels.
const CORNER_MARGIN: f32 = 16.0;
/// Most frames a second a skin draws, however fast the screen is.
const MAX_FRAMES: u32 = 60;
/// Waits after the last move of a drag before saving the position.
const SAVE_DELAY: Duration = Duration::from_millis(600);
/// Delay before restoring a visible overlay at start-up, so the main
/// window comes first.
const STARTUP_DELAY: Duration = Duration::from_millis(400);
/// Waits for the native window after `show()`.
const SETUP_ATTEMPTS: u32 = 40;
const SETUP_RETRY: Duration = Duration::from_millis(25);

/// Holds a skin to [`MAX_FRAMES`]: Slint draws animations at the screen's
/// rate, four times as often on a 240 Hz one.
#[derive(Default)]
struct Pace {
    due: Option<Instant>,
}

impl Pace {
    /// Timers and screens are never exactly on time.
    const SLACK: Duration = Duration::from_millis(1);

    /// Whether a frame may be drawn now; counts it if so.
    fn frame(&mut self, now: Instant) -> bool {
        let interval = Duration::from_secs(1) / MAX_FRAMES;
        let due = self.due.unwrap_or(now);
        if now + Self::SLACK < due {
            return false;
        }
        // Late by more than a frame: start over instead of catching up.
        self.due = Some((due + interval).max(now));
        true
    }
}

pub struct Overlay {
    window: slint::Weak<AppWindow>,
    config: Rc<RefCell<Config>>,
    config_file: PathBuf,
    dir: PathBuf,
    /// The skin's window, created the first time the overlay is shown.
    instance: RefCell<Option<ComponentInstance>>,
    /// Name of the HTML skin that goes in that window, if it is one.
    html_skin: RefCell<Option<String>>,
    /// Its page, once the native window exists.
    page: RefCell<Option<html::Page>>,
    engine_dir: PathBuf,
    /// Pictures taken of pages that bring none, for Settings.
    pictures: PathBuf,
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
    /// In seconds.
    length: f32,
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
        cache_dir: &Path,
        levels: Arc<SoundLevels>,
    ) -> Rc<Self> {
        let dir = config_file
            .parent()
            .map(|parent| parent.join(OVERLAYS_DIR))
            .unwrap_or_else(|| PathBuf::from(OVERLAYS_DIR));
        if let Err(e) = skins::install(&dir) {
            log::warn!("cannot prepare the overlays folder: {e}");
        }
        if config.borrow().overlay.html_skins
            && let Err(e) = skins::install_html(&dir)
        {
            log::warn!("cannot prepare the HTML skins: {e}");
        }
        let overlay = Rc::new(Self {
            window: window.as_weak(),
            config,
            config_file,
            dir,
            instance: RefCell::default(),
            html_skin: RefCell::default(),
            page: RefCell::default(),
            engine_dir: cache_dir.join(ENGINE_DIR),
            pictures: cache_dir.join(PICTURES_DIR),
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
        state.set_html_skins(overlay.html_skins);
        state.set_html_supported(cfg!(windows));
        state.set_html_available(html::available());
        state.set_skin_is_html(skins::is_html(&self.dir, &overlay.skin));
        state.set_skin_bundled(skins::is_bundled(&overlay.skin));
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
        let names: Vec<SharedString> = skins::list(&self.dir, self.html_on())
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
        state.on_set_html_skins(self.with(|o, on: bool| o.set_html_skins(on)));
        state.on_get_webview(|| crate::update_bridge::open_url(WEBVIEW_URL));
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
        state.on_import_files(self.with0(|o| o.import_files()));
        state.on_delete_skin(self.with0(|o| o.delete_skin()));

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
        self.state(|state| {
            state.set_skin(name.into());
            state.set_skin_is_html(skins::is_html(&self.dir, name));
            state.set_skin_bundled(skins::is_bundled(name));
            state.set_skin_error(SharedString::default());
            state.set_notice(SharedString::default());
        });
        self.rebuild();
    }

    /// HTML skins are on and this computer can show them.
    fn html_on(&self) -> bool {
        self.config.borrow().overlay.html_skins && html::available()
    }

    fn set_html_skins(&self, on: bool) {
        // It may have been installed since the app started.
        let available = html::available();
        self.state(|state| state.set_html_available(available));
        let on = on && available;
        if on && let Err(e) = skins::install_html(&self.dir) {
            log::warn!("cannot prepare the HTML skins: {e}");
        }
        self.edit(|config| config.overlay.html_skins = on);
        self.state(|state| state.set_html_skins(on));
        let skin = self.config.borrow().overlay.skin.clone();
        if !on && skins::is_html(&self.dir, &skin) {
            self.set_skin(skins::BUNDLED[0].0);
        }
        if let Some(window) = self.window.upgrade() {
            self.refresh_skin_list(&window);
        }
    }

    fn reload(&self) {
        if let Some(window) = self.window.upgrade() {
            self.refresh_skin_list(&window);
            let state = window.global::<OverlayState>();
            state.set_revision(state.get_revision().wrapping_add(1));
        }
        self.rebuild();
    }

    fn dialog(&self, title: &'static str) -> rfd::FileDialog {
        let dialog = rfd::FileDialog::new().set_title(tr(title));
        match self.window.upgrade() {
            Some(window) => dialog.set_parent(&window.window().window_handle()),
            None => dialog,
        }
    }

    fn import_files(&self) {
        let files = self
            .dialog("Import skins")
            .add_filter(tr("Skins"), &["zip", "slint", "html"])
            .pick_files();
        self.import(&files.unwrap_or_default());
    }

    /// Adds the skins in `sources` and picks the first one that can be used.
    fn import(&self, sources: &[PathBuf]) {
        if sources.is_empty() {
            return;
        }
        let mut names = Vec::new();
        let mut problem = None;
        for source in sources {
            match import::import(source, &self.dir) {
                Ok(added) => names.extend(added),
                Err(e) => {
                    log::warn!("cannot import {}: {e:?}", source.display());
                    problem = Some(e.text());
                }
            }
        }
        if let Some(window) = self.window.upgrade() {
            self.refresh_skin_list(&window);
        }
        let html_on = self.html_on();
        let usable = names
            .iter()
            .find(|name| html_on || !skins::is_html(&self.dir, name));
        if let Some(name) = usable {
            self.set_skin(name);
        }
        let notice = match problem {
            Some(problem) => problem,
            None if usable.is_none() => {
                tr("Imported. Turn on HTML and 3D skins to use it.").to_owned()
            }
            None => trf("Imported: {}", &[&names.join(", ")]),
        };
        self.state(|state| state.set_notice(notice.into()));
    }

    /// Sends the chosen skin to the Recycle Bin. The bundled ones stay: the
    /// player would write them again.
    fn delete_skin(&self) {
        let name = self.config.borrow().overlay.skin.clone();
        let folder = self.dir.join(&name);
        if skins::is_bundled(&name) || !(folder.is_dir() || skins::is_loose(&self.dir, &name)) {
            return;
        }
        // Not in use any more, so nothing holds its files.
        self.set_skin(skins::BUNDLED[0].0);
        let notice = match crate::overlay_files::recycle(&folder) {
            Ok(()) => {
                skins::forget_pictures(&self.pictures, &name);
                trf("{} is in the Recycle Bin.", &[&name])
            }
            Err(e) => {
                log::warn!("cannot delete {}: {e}", folder.display());
                trf("Could not delete {}: {}", &[&name, &e])
            }
        };
        if let Some(window) = self.window.upgrade() {
            self.refresh_skin_list(&window);
        }
        self.state(|state| state.set_notice(notice.into()));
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
            pictures: self.pictures.clone(),
            skin: self.config.borrow().overlay.skin.clone(),
            scale: zoom * window.window().scale_factor(),
            song,
        };
        let weak = window.as_weak();
        let started = preview::start(request, move |outcome| {
            let _ = weak.upgrade_in_event_loop(move |window| {
                let state = window.global::<OverlayState>();
                // A page reports its errors while it runs, not here.
                if !outcome.error.is_empty() || !state.get_skin_is_html() {
                    state.set_skin_error(outcome.error.into());
                }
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
        // The page goes before the window it lives in.
        let page = self.page.borrow_mut().take();
        drop(page);
        *self.html_skin.borrow_mut() = None;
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
        let is_html = skins::is_html(&self.dir, &skin);
        let compiled = if is_html && !self.html_on() {
            Err(format!("{skin}: HTML skins are off or WebView2 is missing"))
        } else {
            skins::compile(&self.dir, &skin)
        };
        *self.html_skin.borrow_mut() = (is_html && compiled.is_ok()).then(|| skin.clone());
        let definition = match compiled {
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
        let mut pace = Pace::default();
        instance
            .window()
            .on_winit_window_event(move |window, event| {
                match event {
                    winit::event::WindowEvent::RedrawRequested if !pace.frame(Instant::now()) => {
                        // Asked for again, so the last change is never lost.
                        window.request_redraw();
                        return EventResult::PreventDefault;
                    }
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
            length,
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
        let weak = self.self_weak.borrow().clone();
        let active = playing && self.shown.get();
        self.with_sound_target(|target| {
            self.sound.sync(target, active, move || {
                if let Some(overlay) = weak.upgrade() {
                    overlay.with_sound_target(|target| overlay.sound.tick(target));
                }
            });
        });
    }

    /// The page of an HTML skin, or else the Slint skin.
    fn with_sound_target(&self, action: impl FnOnce(&dyn SoundTarget)) {
        if self.html_skin.borrow().is_some() {
            if let Some(page) = self.page.borrow().as_ref() {
                action(page);
            }
        } else if let Some(instance) = self.instance.borrow().as_ref() {
            action(instance);
        }
    }

    /// Starts the HTML skin inside the overlay's window, which exists by
    /// now. The song follows once the page says it is ready.
    fn open_page(&self) {
        let Some(skin) = self.html_skin.borrow().clone() else {
            return;
        };
        let opened = {
            let instance = self.instance.borrow();
            let Some(instance) = instance.as_ref() else {
                return;
            };
            let weak = self.self_weak.borrow().clone();
            html::Page::open(
                instance.window(),
                &self.dir,
                &skin,
                self.engine_dir.clone(),
                move |message| {
                    // Out of the engine's own call first.
                    let weak = weak.clone();
                    Timer::single_shot(Duration::ZERO, move || {
                        if let Some(overlay) = weak.upgrade() {
                            overlay.page_message(message);
                        }
                    });
                },
            )
        };
        match opened {
            Ok(page) => {
                let (scale, opacity) = {
                    let overlay = &self.config.borrow().overlay;
                    (overlay.scale, overlay.opacity)
                };
                page.set_scale(scale);
                // A picture is taken of the page as it is, then it fades.
                if self.missing_picture().is_none() {
                    page.set_opacity(opacity);
                }
                page.set_shown(self.shown.get());
                *self.page.borrow_mut() = Some(page);
            }
            Err(e) => {
                log::warn!("cannot open the overlay page {skin}: {e}");
                self.state(|state| state.set_skin_error(e.as_str().into()));
            }
        }
    }

    /// Where a picture of the page on the desktop should go, when Settings
    /// has none to show for it.
    fn missing_picture(&self) -> Option<PathBuf> {
        let skin = self.html_skin.borrow().clone()?;
        let file = skins::taken_picture(&self.dir, &self.pictures, &skin)?;
        (!file.exists()).then_some(file)
    }

    /// Takes that picture once the page has had time to settle.
    fn take_picture_soon(&self) {
        if self.missing_picture().is_none() {
            return;
        }
        let weak = self.self_weak.borrow().clone();
        Timer::single_shot(PICTURE_DELAY, move || {
            if let Some(overlay) = weak.upgrade()
                && !overlay.take_picture()
            {
                let opacity = overlay.config.borrow().overlay.opacity;
                overlay.apply_opacity(opacity);
            }
        });
    }

    /// Returns whether one is on its way; the opacity comes back after it.
    fn take_picture(&self) -> bool {
        let (Some(file), Some(skin)) = (self.missing_picture(), self.html_skin.borrow().clone())
        else {
            return false;
        };
        let page = self.page.borrow();
        // A hidden page draws nothing.
        let Some(page) = page.as_ref().filter(|_| self.shown.get()) else {
            return false;
        };
        skins::forget_pictures(&self.pictures, &skin);
        if let Err(e) = std::fs::create_dir_all(&self.pictures) {
            log::debug!("cannot keep pictures of skins: {e}");
            return false;
        }
        // Whole or not at all: it gets its name once it is complete.
        let unfinished = self.pictures.join(UNFINISHED_PICTURE);
        let weak = self.self_weak.borrow().clone();
        page.take_picture(&unfinished.clone(), move |taken| {
            // Out of the engine's own call first.
            Timer::single_shot(Duration::ZERO, move || {
                if taken && let Err(e) = std::fs::rename(&unfinished, &file) {
                    log::debug!("cannot keep the picture of a skin: {e}");
                }
                if let Some(overlay) = weak.upgrade() {
                    let opacity = overlay.config.borrow().overlay.opacity;
                    overlay.apply_opacity(opacity);
                    overlay.state(|state| {
                        state.set_revision(state.get_revision().wrapping_add(1));
                    });
                }
            });
        })
    }

    fn page_message(&self, message: html::Message) {
        match message {
            html::Message::Loaded => {
                // Set before it loaded, the opacity did not reach the page.
                if self.missing_picture().is_none() {
                    let opacity = self.config.borrow().overlay.opacity;
                    self.apply_opacity(opacity);
                }
                self.take_picture_soon();
            }
            html::Message::Ready => {
                if let Some(page) = self.page.borrow().as_ref() {
                    page.set_ready();
                }
                if self.missing_picture().is_none() {
                    let opacity = self.config.borrow().overlay.opacity;
                    self.apply_opacity(opacity);
                }
                *self.last.borrow_mut() = Feed::default();
                self.tick();
            }
            html::Message::Drag => self.drag(),
            html::Message::Sound(fps) => {
                if let Some(page) = self.page.borrow().as_ref() {
                    page.set_sound_fps(fps);
                }
            }
            html::Message::Error(error) => {
                log::warn!("overlay page: {error}");
                self.state(|state| state.set_skin_error(error.as_str().into()));
            }
        }
    }

    fn push(&self, next: Feed) {
        let mut last = self.last.borrow_mut();
        if self.html_skin.borrow().is_some() {
            if let Some(page) = self.page.borrow().as_ref()
                && next != *last
            {
                if last.title.is_empty()
                    || next.cover != last.cover
                    || next.has_cover != last.has_cover
                {
                    page.set_cover(next.has_cover.then(|| next.cover.to_rgba8()).flatten());
                }
                page.send_song(&next);
                *last = next;
            }
            return;
        }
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
        if let Some(page) = self.page.borrow().as_ref() {
            page.set_shown(true);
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
                    overlay.open_page();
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
        if let Some(page) = self.page.borrow().as_ref() {
            page.set_shown(false);
        }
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
        if let Some(page) = self.page.borrow().as_ref() {
            page.set_opacity(value);
        }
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
        if let Some(page) = self.page.borrow().as_ref() {
            page.set_scale(value);
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fast_screens_still_get_sixty_frames() {
        for rate in [60_u32, 75, 144, 240] {
            let start = Instant::now();
            let mut pace = Pace::default();
            let drawn = (0..rate * 10)
                .filter(|tick| pace.frame(start + Duration::from_secs(1) / rate * *tick))
                .count();
            assert!((595..=602).contains(&drawn), "{rate} Hz: {drawn} in 10 s");
        }
    }
}
