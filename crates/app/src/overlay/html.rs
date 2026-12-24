//! HTML skins: a page drawn by WebView2 (the web engine that comes with
//! Windows) inside the overlay's window. Optional and off by default: the
//! engine is only started while an HTML skin is on the desktop.
//!
//! A skin is code somebody else may have written, so the page is shut in: it
//! gets the files of its own folder and nothing else, no network included.
//! A loose page gets only itself.

use std::borrow::Cow;
use std::cell::Cell;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use music_core::audio::levels::SoundStats;
use slint::{Rgba8Pixel, SharedPixelBuffer};
use webview2_com::CapturePreviewCompletedHandler;
use webview2_com::Microsoft::Web::WebView2::Win32::COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG;
use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_NORMAL;
use windows::Win32::System::Com::{STGM_CREATE, STGM_WRITE};
use windows::Win32::UI::Shell::SHCreateStreamOnFileEx;
use windows::core::HSTRING;
use wry::http::{Response, StatusCode, header};
use wry::{
    NewWindowResponse, PermissionResponse, WebContext, WebView, WebViewBuilder,
    WebViewBuilderExtWindows, WebViewExtWindows,
};

use super::Feed;
use super::skins::{HTML_API, HTML_API_FILE, HTML_FILE, LIB_DIR, LIB_FILES, encode, is_loose};
use super::sound::{MAX_FPS, SoundTarget};

const SCHEME: &str = "skin";
/// How WebView2 names the pages of `SCHEME`.
const ORIGIN: &str = "http://skin.localhost/";
const COVER_PATH: &str = "__cover";
/// The files an OBS widget reads, so one works here as it is.
const SONG_FILE: &str = "nowplaying.json";
const COVER_FILE: &str = "cover.png";
const CSP: &str = "default-src 'none'; script-src 'self' 'unsafe-inline'; \
    style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; \
    font-src 'self' data:; media-src 'self' data: blob:; \
    connect-src 'self' data: blob:; base-uri 'none'; form-action 'none'";
/// The first line is what wry passes by default. The next ones close the ways
/// out a content policy does not cover (name lookups, WebRTC). The last
/// line keeps animations made with CSS off the compositor, which would run
/// them at the screen's own rate, and draws at most half of a fast screen's
/// frames; `SETUP` brings that down to 60 a second.
const BROWSER_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection \
    --host-resolver-rules=\"MAP * ~NOTFOUND\" \
    --force-webrtc-ip-handling-policy=disable_non_proxied_udp \
    --disable-background-networking \
    --enable-features=ThrottleMainFrameTo60Hz --disable-threaded-animation";
/// Runs before the skin: at most 60 frames a second (scripts wait their turn,
/// CSS animations move in 60 steps a second), dragging, no browser menu, errors for Settings.
const SETUP: &str = "\
(() => {
  const FRAME = 1000 / 60;
  const native = requestAnimationFrame.bind(window);
  let waiting = new Map(), current = new Map();
  let next = 0, due = 0, asked = false;
  const ask = () => {
    asked = true;
    const early = due - performance.now() - 5;
    if (early > 4) setTimeout(() => native(run), early);
    else native(run);
  };
  const run = (now) => {
    if (now < due - 1) return ask();
    due = Math.max(due, now - FRAME) + FRAME;
    asked = false;
    current = waiting;
    waiting = new Map();
    for (const callback of current.values()) {
      try { callback(now); } catch (e) { reportError(e); }
    }
  };
  window.requestAnimationFrame = (callback) => {
    waiting.set(++next, callback);
    if (!asked) ask();
    return next;
  };
  window.cancelAnimationFrame = (id) => { waiting.delete(id); current.delete(id); };
})();
(() => {
  const done = new WeakSet();
  const limit = (animation) => {
    const effect = animation.effect;
    if (!effect || done.has(animation)) return;
    done.add(animation);
    const { duration, easing } = effect.getTiming();
    if (easing !== 'linear' || !(duration > 0)) return;
    effect.updateTiming({ easing: `steps(${Math.max(1, Math.round(duration * 0.06))})` });
  };
  addEventListener('animationstart', () => document.getAnimations().forEach(limit), true);
  const animate = Element.prototype.animate;
  Element.prototype.animate = function (...args) {
    const animation = animate.apply(this, args);
    limit(animation);
    return animation;
  };
})();
addEventListener('mousedown', (e) => {
  if (e.button === 0) { e.preventDefault(); window.ipc.postMessage('drag'); }
});
addEventListener('load', () => window.ipc.postMessage('loaded'));
addEventListener('contextmenu', (e) => e.preventDefault());
addEventListener('dragstart', (e) => e.preventDefault());
let lastError = '';
addEventListener('error', (e) => {
  // An image left without a picture (a song with no cover) is no mistake.
  if (e.target?.getAttribute?.('src') === '') return;
  const file = String(e.filename || e.target?.src || '').split('/').pop();
  const error = `error:${file}:${e.lineno || 0}: ${e.message || 'cannot load file'}`;
  if (error !== lastError) window.ipc.postMessage(error);
  lastError = error;
}, true);
addEventListener('unhandledrejection', (e) => window.ipc.postMessage(`error:${e.reason}`));
";
const MAX_ERROR_CHARS: usize = 300;

/// What a page tells the player.
pub enum Message {
    /// Everything in the page has loaded, whether or not it takes data.
    Loaded,
    /// The skin has loaded and takes data.
    Ready,
    Drag,
    /// It wants sound statistics, this many times a second.
    Sound(i32),
    Error(String),
}

impl Message {
    fn parse(text: &str) -> Option<Self> {
        match text {
            "loaded" => Some(Self::Loaded),
            "ready" => Some(Self::Ready),
            "drag" => Some(Self::Drag),
            _ => {
                if let Some(fps) = text.strip_prefix("sound:") {
                    let fps: i32 = fps.parse().ok()?;
                    return Some(Self::Sound(fps.clamp(1, MAX_FPS)));
                }
                let error = text.strip_prefix("error:")?;
                Some(Self::Error(error.chars().take(MAX_ERROR_CHARS).collect()))
            }
        }
    }
}

/// WebView2 is installed: part of Windows 11, and of Windows 10 through
/// Windows Update.
pub fn available() -> bool {
    wry::webview_version().is_ok()
}

/// The song as files for the page.
#[derive(Default)]
struct Cover {
    /// Changes with the picture.
    number: u32,
    file: Vec<u8>,
    /// What `SONG_FILE` holds.
    song: String,
}

fn lock(cover: &Mutex<Cover>) -> std::sync::MutexGuard<'_, Cover> {
    cover.lock().unwrap_or_else(PoisonError::into_inner)
}

pub struct Page {
    // Closed before the context it was made from.
    webview: WebView,
    _context: WebContext,
    cover: Arc<Mutex<Cover>>,
    ready: Cell<bool>,
    sound_fps: Cell<Option<i32>>,
}

impl Page {
    /// Opens the skin's page over the whole `window`. `on_message` runs
    /// inside a call from the engine: it must not touch the page itself.
    pub fn open(
        window: &slint::Window,
        dir: &Path,
        skin: &str,
        engine_data: PathBuf,
        on_message: impl Fn(Message) + 'static,
    ) -> Result<Self, String> {
        let root = dir.join(skin).canonicalize().map_err(|e| e.to_string())?;
        let address = if is_loose(dir, skin) {
            format!("{SCHEME}://localhost/{}", encode(skin))
        } else {
            format!("{SCHEME}://localhost/{}/{HTML_FILE}", encode(skin))
        };
        let cover = Arc::new(Mutex::new(Cover::default()));
        let served_cover = cover.clone();
        let name = skin.to_owned();
        let mut context = WebContext::new(Some(engine_data));
        let webview = WebViewBuilder::new_with_web_context(&mut context)
            .with_transparent(true)
            .with_focused(false)
            .with_devtools(false)
            .with_hotkeys_zoom(false)
            .with_clipboard(false)
            .with_browser_accelerator_keys(false)
            .with_default_context_menus(false)
            .with_additional_browser_args(BROWSER_ARGS)
            .with_initialization_script(SETUP)
            .with_custom_protocol(SCHEME.into(), move |_, request| {
                let found = serve(&root, &name, &served_cover, request.uri().path());
                respond(found)
            })
            .with_navigation_handler(|url| url.starts_with(ORIGIN))
            .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
            .with_download_started_handler(|_, _| false)
            .with_permission_handler(|_| PermissionResponse::Deny)
            .with_ipc_handler(move |request| {
                if let Some(message) = Message::parse(request.body()) {
                    on_message(message);
                }
            })
            .with_url(address)
            .build(&window.window_handle())
            .map_err(|e| e.to_string())?;
        Ok(Self {
            webview,
            _context: context,
            cover,
            ready: Cell::new(false),
            sound_fps: Cell::new(None),
        })
    }

    pub fn set_ready(&self) {
        self.ready.set(true);
    }

    /// Saves what the page shows now as a PNG in `file`. `done` runs inside a
    /// call from the engine and says whether it worked. Returns false, and
    /// never calls it, when the picture could not even be started.
    pub fn take_picture(&self, file: &Path, done: impl FnOnce(bool) + 'static) -> bool {
        let path = HSTRING::from(file);
        let handler = CapturePreviewCompletedHandler::create(Box::new(move |result| {
            if let Err(e) = &result {
                log::debug!("cannot take a picture of the overlay page: {e}");
            }
            done(result.is_ok());
            Ok(())
        }));
        // SAFETY: plain calls on objects that are alive; the engine keeps its
        // own reference to the stream and the handler until it is done.
        let started = unsafe {
            SHCreateStreamOnFileEx(
                &path,
                (STGM_CREATE | STGM_WRITE).0,
                FILE_ATTRIBUTE_NORMAL.0,
                true,
                None,
            )
            .and_then(|stream| {
                self.webview.webview().CapturePreview(
                    COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG,
                    &stream,
                    &handler,
                )
            })
        };
        started
            .inspect_err(|e| log::debug!("cannot take a picture of the overlay page: {e}"))
            .is_ok()
    }

    fn is_ready(&self) -> bool {
        self.ready.get()
    }

    pub fn set_sound_fps(&self, fps: i32) {
        self.sound_fps.set(Some(fps));
    }

    /// The page follows the overlay's Size setting; the screen's own scale
    /// is the engine's business.
    pub fn set_scale(&self, scale: f32) {
        if let Err(e) = self.webview.zoom(f64::from(scale)) {
            log::debug!("cannot scale the overlay page: {e}");
        }
    }

    pub fn set_opacity(&self, opacity: f32) {
        self.run(&format!(
            "document.documentElement.style.opacity = {opacity};"
        ));
    }

    /// A hidden page stops drawing.
    pub fn set_shown(&self, shown: bool) {
        if let Err(e) = self.webview.set_visible(shown) {
            log::debug!("cannot show or hide the overlay page: {e}");
        }
    }

    /// Replaces the cover the page can ask for.
    pub fn set_cover(&self, pixels: Option<SharedPixelBuffer<Rgba8Pixel>>) {
        let mut cover = lock(&self.cover);
        cover.number = cover.number.wrapping_add(1);
        cover.file = pixels.as_ref().map(bitmap).unwrap_or_default();
    }

    pub fn send_song(&self, song: &Feed) {
        let mut cover = lock(&self.cover);
        let has_cover = song.has_cover && !cover.file.is_empty();
        cover.song = song_file(song, has_cover);
        let url = if has_cover {
            format!("/{COVER_PATH}/{}.bmp", cover.number)
        } else {
            String::new()
        };
        drop(cover);
        if !self.is_ready() {
            return;
        }
        self.run(&format!(
            "__savepoint?.song({{playing:{},title:{},artist:{},album:{},cover:{},hasCover:{has_cover},\
             progress:{},hasTime:{},elapsed:{},duration:{},remaining:{}}})",
            song.playing,
            quote(&song.title),
            quote(&song.artist),
            quote(&song.album),
            quote(&url),
            song.progress,
            song.has_time,
            quote(&song.elapsed),
            quote(&song.duration),
            quote(&song.remaining),
        ));
    }

    fn run(&self, script: &str) {
        if let Err(e) = self.webview.evaluate_script(script) {
            log::debug!("overlay page: {e}");
        }
    }
}

impl SoundTarget for Page {
    fn wanted_fps(&self) -> Option<i32> {
        self.sound_fps.get()
    }

    fn send(&self, _old: &SoundStats, next: &SoundStats) {
        self.run(&format!(
            "__savepoint?.sound({{level:{},bass:{},mid:{},treble:{},beat:{},bands:{:?}}})",
            next.level, next.bass, next.mid, next.treble, next.beat, next.bands,
        ));
    }
}

/// The song the way OBS widgets read it. Sound statistics stay off there.
fn song_file(song: &Feed, has_cover: bool) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let milliseconds = |seconds: f32| (f64::from(seconds) * 1000.0) as u64;
    let line = if song.artist.is_empty() {
        song.title.to_string()
    } else {
        format!("{} — {}", song.title, song.artist)
    };
    let length = if song.has_time {
        milliseconds(song.length).to_string()
    } else {
        "null".into()
    };
    format!(
        r#"{{"visible":true,"title":{},"artist":{},"album":{},"line":{},"cover":{has_cover},"playing":{},"position_ms":{},"duration_ms":{length},"at_ms":{now},"sound":false,"stamp":{now}}}"#,
        quote(&song.title),
        quote(&song.artist),
        quote(&song.album),
        quote(&line),
        song.playing,
        milliseconds(song.progress * song.length),
    )
}

/// A file the page asked for: its type and content.
type Served = (&'static str, Cow<'static, [u8]>);

/// `/savepoint.js` and `/lib/...` come from the program, `/<skin>/...` from
/// the skin's folder. A loose page is `/<skin>` and has nothing else.
/// The song's files are next to the page. Anything else does not exist.
fn serve(root: &Path, skin: &str, cover: &Mutex<Cover>, path: &str) -> Option<Served> {
    let path = decode(path)?;
    let (first, rest) = match path.trim_start_matches('/').split_once('/') {
        Some(parts) => parts,
        None => (path.trim_start_matches('/'), ""),
    };
    if first == HTML_API_FILE && rest.is_empty() {
        return Some((mime(HTML_API_FILE), Cow::Borrowed(HTML_API.as_bytes())));
    }
    let plain = if first == skin {
        rest
    } else {
        path.trim_start_matches('/')
    };
    if plain == SONG_FILE {
        let song = lock(cover).song.clone();
        return (!song.is_empty()).then(|| (mime(SONG_FILE), Cow::Owned(song.into_bytes())));
    }
    let own_cover = first == skin && root.join(COVER_FILE).is_file();
    if first == COVER_PATH || (plain == COVER_FILE && !own_cover) {
        let file = lock(cover).file.clone();
        return (!file.is_empty()).then_some(("image/bmp", Cow::Owned(file)));
    }
    if first == LIB_DIR {
        let (name, text) = LIB_FILES.iter().find(|(name, _)| *name == rest)?;
        return Some((mime(name), Cow::Borrowed(text.as_bytes())));
    }
    if first != skin {
        return None;
    }
    if root.is_file() {
        let content = rest.is_empty().then(|| std::fs::read(root).ok())??;
        return Some((mime(HTML_FILE), Cow::Owned(content)));
    }
    // Plain names only, checked before the disk is touched: a network path
    // would already reach out of the computer when it is looked up.
    let relative = Path::new(rest);
    if !relative
        .components()
        .all(|part| matches!(part, Component::Normal(_)))
    {
        return None;
    }
    // A page made to sit next to it asks for it by its plain name.
    if rest == HTML_API_FILE {
        return Some((mime(HTML_API_FILE), Cow::Borrowed(HTML_API.as_bytes())));
    }
    // Links in the folder must not lead outside either.
    let file = root.join(relative).canonicalize().ok()?;
    if !file.starts_with(root) {
        return None;
    }
    let content = std::fs::read(&file).ok()?;
    Some((mime(rest), Cow::Owned(content)))
}

fn respond(found: Option<Served>) -> Response<Cow<'static, [u8]>> {
    let (status, (kind, content)) = match found {
        Some(served) => (StatusCode::OK, served),
        None => (
            StatusCode::NOT_FOUND,
            ("text/plain", Cow::Borrowed(&[][..])),
        ),
    };
    let mut response = Response::new(content);
    *response.status_mut() = status;
    for (name, value) in [
        (header::CONTENT_TYPE, kind),
        (header::CONTENT_SECURITY_POLICY, CSP),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        // Reload must see edited files.
        (header::CACHE_CONTROL, "no-store"),
    ] {
        response
            .headers_mut()
            .insert(name, header::HeaderValue::from_static(value));
    }
    response
}

fn mime(name: &str) -> &'static str {
    let extension = name.rsplit('.').next().unwrap_or_default();
    match extension.to_ascii_lowercase().as_str() {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" | "gltf" => "application/json",
        "glb" => "model/gltf-binary",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        _ => "application/octet-stream",
    }
}

fn decode(path: &str) -> Option<String> {
    let mut bytes = path.bytes();
    let mut decoded = Vec::with_capacity(path.len());
    while let Some(byte) = bytes.next() {
        if byte == b'%' {
            let digit = |b: Option<u8>| char::from(b?).to_digit(16);
            decoded.push((digit(bytes.next())? * 16 + digit(bytes.next())?) as u8);
        } else {
            decoded.push(byte);
        }
    }
    String::from_utf8(decoded).ok()
}

/// Text as a JavaScript string. Tags are full of surprises.
fn quote(text: &str) -> String {
    let mut quoted = String::with_capacity(text.len() + 2);
    quoted.push('"');
    for c in text.chars() {
        match c {
            '"' | '\\' => {
                quoted.push('\\');
                quoted.push(c);
            }
            c if c.is_control() || matches!(c, '<' | '\u{2028}' | '\u{2029}') => {
                quoted.push_str(&format!("\\u{:04x}", u32::from(c)));
            }
            c => quoted.push(c),
        }
    }
    quoted.push('"');
    quoted
}

/// An uncompressed BMP: nothing to encode, and it never leaves memory.
fn bitmap(pixels: &SharedPixelBuffer<Rgba8Pixel>) -> Vec<u8> {
    const HEADERS: u32 = 14 + 40;
    let (width, height) = (pixels.width(), pixels.height());
    let size = width * height * 4;
    let mut file = Vec::with_capacity((HEADERS + size) as usize);
    file.extend(b"BM");
    for value in [HEADERS + size, 0, HEADERS, 40, width] {
        file.extend(value.to_le_bytes());
    }
    // Negative: the first row is the top one.
    file.extend((-(height as i32)).to_le_bytes());
    file.extend(1u16.to_le_bytes());
    file.extend(32u16.to_le_bytes());
    for value in [0, size, 0, 0, 0, 0] {
        file.extend(value.to_le_bytes());
    }
    for pixel in pixels.as_slice() {
        file.extend([pixel.b, pixel.g, pixel.r, 255]);
    }
    file
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_cannot_break_out_of_its_string() {
        assert_eq!(quote("a\"b\\c"), r#""a\"b\\c""#);
        assert_eq!(quote("</script>\n"), r#""\u003c/script>\u000a""#);
        assert_eq!(quote("日本 é\u{2028}"), "\"日本 é\\u2028\"");
    }

    #[test]
    fn names_survive_the_address() {
        for name in ["neon", "Mi skin ñ 100%", "日本"] {
            assert_eq!(decode(&encode(name)).as_deref(), Some(name));
        }
        assert_eq!(decode("%4"), None);
        assert_eq!(decode("%zz"), None);
    }

    #[test]
    fn only_the_skins_own_files_are_served() {
        let dir = std::env::temp_dir().join(format!("savepoint-html-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for skin in ["mine", "other"] {
            std::fs::create_dir_all(dir.join(skin)).expect("dir");
            std::fs::write(dir.join(skin).join(HTML_FILE), skin).expect("write");
        }
        std::fs::write(dir.join("secret.txt"), "no").expect("write");
        let root = dir.join("mine").canonicalize().expect("root");
        let cover = Mutex::new(Cover::default());
        let get = |path: &str| serve(&root, "mine", &cover, path);

        assert_eq!(get("/mine/overlay.html").expect("page").1.as_ref(), b"mine");
        assert!(get("/savepoint.js").is_some());
        assert!(get("/lib/three.js").is_some());
        let secret = dir.join("secret.txt");
        for path in [
            "/other/overlay.html",
            "/secret.txt",
            "/mine/../secret.txt",
            "/mine/..%2fsecret.txt",
            "/mine/..%5Csecret.txt",
            "/mine/%2F%2Fserver%2Fshare%2Fx",
            "/mine/%5C%5Cserver%5Cshare%5Cx",
            "/mine/missing.png",
            "/lib/../savepoint.js",
            "/__cover/1.bmp",
            &format!("/mine/{}", encode(&secret.to_string_lossy())),
        ] {
            assert!(get(path).is_none(), "{path}");
        }

        // A loose page: itself and what the program gives, nothing around it.
        std::fs::write(dir.join("one.html"), "one").expect("write");
        let root = dir.join("one.html").canonicalize().expect("root");
        let get = |path: &str| serve(&root, "one.html", &cover, path);
        assert_eq!(get("/one.html").expect("page").1.as_ref(), b"one");
        assert!(get("/savepoint.js").is_some());
        for path in ["/secret.txt", "/one.html/secret.txt", "/mine/overlay.html"] {
            assert!(get(path).is_none(), "{path}");
        }

        // What an OBS widget reads, once there is a song.
        assert!(get("/nowplaying.json").is_none() && get("/cover.png").is_none());
        lock(&cover).song = "{}".into();
        lock(&cover).file = vec![1];
        assert_eq!(get("/nowplaying.json").expect("song").1.as_ref(), b"{}");
        assert_eq!(get("/cover.png").expect("cover").1.as_ref(), [1]);
        let root = dir.join("mine").canonicalize().expect("root");
        assert!(serve(&root, "mine", &cover, "/mine/nowplaying.json").is_some());
        std::fs::write(dir.join("mine").join(COVER_FILE), "own").expect("write");
        let own = serve(&root, "mine", &cover, "/mine/cover.png").expect("own");
        assert_eq!(own.1.as_ref(), b"own");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn obs_widgets_get_their_song() {
        let song = Feed {
            playing: true,
            title: "A \"b\"".into(),
            artist: "C".into(),
            progress: 0.5,
            has_time: true,
            length: 60.0,
            ..Feed::default()
        };
        let file = song_file(&song, false);
        assert!(file.contains(
            r#""title":"A \"b\"","artist":"C","album":"","line":"A \"b\" — C","cover":false,"playing":true,"position_ms":30000,"duration_ms":60000,"#
        ), "{file}");
    }

    #[test]
    fn covers_become_bitmaps() {
        let mut pixels = SharedPixelBuffer::<Rgba8Pixel>::new(2, 1);
        pixels.make_mut_slice()[0] = Rgba8Pixel::new(1, 2, 3, 255);
        let file = bitmap(&pixels);
        assert_eq!(file.len(), 54 + 8);
        assert_eq!(file[2..6], 62u32.to_le_bytes());
        assert_eq!(file[54..58], [3, 2, 1, 255]);
    }

    #[test]
    fn page_messages() {
        assert!(matches!(Message::parse("sound:500"), Some(Message::Sound(fps)) if fps == MAX_FPS));
        assert!(Message::parse("sound:x").is_none());
        assert!(Message::parse("anything").is_none());
    }
}
