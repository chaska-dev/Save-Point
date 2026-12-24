//! A picture of a skin for Settings, drawn without opening any window.
//!
//! Slint keeps its platform per thread, so each picture is made on a short-
//! lived thread with a platform of its own that draws into memory. The main
//! window never waits for it, and the compiled skin is freed with the thread.

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use slint::platform::software_renderer::{
    MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType,
};
use slint::platform::{Platform, PlatformError, WindowAdapter, WindowEvent};
use slint::{ComponentHandle, Image, PhysicalSize, Rgba8Pixel, SharedPixelBuffer};
use slint_interpreter::{ComponentDefinition, ComponentInstance, Value};

use super::skins;

/// Skins may move when a song starts: they get this long, in simulated
/// time, to settle before the picture is taken.
const SETTLE: Duration = Duration::from_secs(4);
const STEP: Duration = Duration::from_millis(50);
/// Steps between two drawings on the way (drawing creates the parts of a
/// skin that appear later, which start their own motion).
const STEPS_PER_DRAW: u32 = 10;
/// Largest side of a picture, in pixels.
const MAX_SIDE: f32 = 2000.0;

/// What to draw.
pub struct Request {
    pub dir: PathBuf,
    /// Where the pictures taken of pages are.
    pub pictures: PathBuf,
    pub skin: String,
    /// Physical pixels per logical pixel of the skin.
    pub scale: f32,
    /// The song that is playing; the skin's sample one when there is none.
    pub song: Option<Song>,
}

pub struct Song {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub cover: Option<SharedPixelBuffer<Rgba8Pixel>>,
}

/// The drawn skin, premultiplied, with the skin's own size.
pub struct Picture {
    pub pixels: SharedPixelBuffer<Rgba8Pixel>,
    pub width: f32,
    pub height: f32,
}

pub struct Outcome {
    pub picture: Option<Picture>,
    /// Why the skin did not compile (the default one was drawn instead).
    pub error: String,
}

/// Draws `request` on a new thread and hands the outcome to `done`, which
/// runs on that thread.
pub fn start(request: Request, done: impl FnOnce(Outcome) + Send + 'static) -> std::io::Result<()> {
    std::thread::Builder::new()
        .name("skin-preview".into())
        .spawn(move || {
            // A skin that panics must not leave Settings waiting.
            let outcome = std::panic::catch_unwind(|| draw(&request)).unwrap_or_else(|_| Outcome {
                picture: None,
                error: String::new(),
            });
            done(outcome);
        })
        .map(|_| ())
}

struct Offscreen {
    window: Rc<MinimalSoftwareWindow>,
    now: Rc<Cell<Duration>>,
}

impl Platform for Offscreen {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(self.window.clone())
    }

    fn duration_since_start(&self) -> Duration {
        self.now.get()
    }
}

fn draw(request: &Request) -> Outcome {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    let now = Rc::new(Cell::new(Duration::ZERO));
    let platform = Offscreen {
        window: window.clone(),
        now: now.clone(),
    };
    if let Err(e) = slint::platform::set_platform(Box::new(platform)) {
        log::warn!("cannot prepare the skin preview: {e}");
        return Outcome {
            picture: None,
            error: String::new(),
        };
    }
    let (definition, error) =
        match skins::compile_picture(&request.dir, &request.pictures, &request.skin) {
            Ok(definition) => (Some(definition), String::new()),
            Err(error) => (
                skins::compile_builtin(&request.dir, skins::BUNDLED[0].0).ok(),
                error,
            ),
        };
    let picture = definition.and_then(|definition| {
        paint(&definition, request, &window, &now)
            .inspect_err(|e| log::warn!("cannot draw the skin preview: {e}"))
            .ok()
    });
    Outcome { picture, error }
}

fn paint(
    definition: &ComponentDefinition,
    request: &Request,
    window: &MinimalSoftwareWindow,
    now: &Cell<Duration>,
) -> Result<Picture, PlatformError> {
    let instance = definition.create()?;
    if let Some(song) = &request.song {
        set_song(&instance, song);
    }
    let length = |name: &str| match instance.get_property(name) {
        Ok(Value::Number(n)) if n > 0.0 => n as f32,
        _ => 1.0,
    };
    let (width, height) = (length("natural-width"), length("natural-height"));
    let scale = request.scale.clamp(0.05, MAX_SIDE / width.max(height));
    window.dispatch_event(WindowEvent::ScaleFactorChanged {
        scale_factor: scale,
    });
    let size = PhysicalSize::new(
        ((width * scale).round() as u32).max(1),
        ((height * scale).round() as u32).max(1),
    );
    window.set_size(size);
    instance.show()?;

    let mut pixels = vec![PremultipliedRgbaColor::default(); (size.width * size.height) as usize];
    let mut redraw = || {
        pixels.fill(PremultipliedRgbaColor::default());
        window.request_redraw();
        window.draw_if_needed(|renderer| {
            renderer.render(&mut pixels, size.width as usize);
        });
    };
    redraw();
    for step in 1..=(SETTLE.as_millis() / STEP.as_millis()) as u32 {
        now.set(now.get() + STEP);
        slint::platform::update_timers_and_animations();
        if step % STEPS_PER_DRAW == 0 {
            redraw();
        }
    }
    redraw();
    // A shown window keeps its skin alive, and the skin the window: without
    // this neither is ever freed.
    instance.hide()?;

    let mut buffer = SharedPixelBuffer::<Rgba8Pixel>::new(size.width, size.height);
    for (to, from) in buffer.make_mut_slice().iter_mut().zip(&pixels) {
        *to = Rgba8Pixel::new(from.red, from.green, from.blue, from.alpha);
    }
    Ok(Picture {
        pixels: buffer,
        width,
        height,
    })
}

fn set_song(instance: &ComponentInstance, song: &Song) {
    let set = |name: &str, value: Value| {
        if let Err(e) = instance.set_global_property(skins::GLOBAL, name, value) {
            log::debug!("preview property {name}: {e}");
        }
    };
    set("title", Value::String(song.title.as_str().into()));
    set("artist", Value::String(song.artist.as_str().into()));
    set("album", Value::String(song.album.as_str().into()));
    set("has-cover", Value::Bool(song.cover.is_some()));
    if let Some(cover) = &song.cover {
        set("cover", Value::Image(Image::from_rgba8(cover.clone())));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draws_the_bundled_skins_at_the_asked_scale() {
        let dir = std::env::temp_dir().join(format!("savepoint-preview-{}", std::process::id()));
        skins::install(&dir).expect("install");
        for skin in ["save-point", "missing"] {
            let request = Request {
                dir: dir.clone(),
                pictures: PathBuf::new(),
                skin: skin.into(),
                scale: 0.5,
                song: Some(Song {
                    title: "Song".into(),
                    artist: "Artist".into(),
                    album: String::new(),
                    cover: None,
                }),
            };
            let (sender, receiver) = std::sync::mpsc::channel();
            start(request, move |outcome| {
                let _ = sender.send(outcome);
            })
            .expect("thread");
            let outcome = receiver.recv().expect("outcome");
            // An unknown skin reports why and shows the default one.
            assert_eq!(outcome.error.is_empty(), skin == "save-point");
            let picture = outcome.picture.expect("picture");
            assert_eq!((picture.width, picture.height), (360.0, 108.0));
            assert_eq!((picture.pixels.width(), picture.pixels.height()), (180, 54));
            // See-through margin, painted card.
            let pixels = picture.pixels.as_slice();
            assert_eq!(pixels[0].a, 0);
            assert!(pixels[27 * 180 + 90].a > 200);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
