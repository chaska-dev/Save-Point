//! Pictures of the user's own HTML overlays, for the preview in Settings.
//!
//! The player does not render HTML. A browser that is already installed
//! (Edge, Chrome or Brave) is started without a window, takes one picture
//! and closes. It works on a copy of the overlay next to a sample song, so
//! the real files are never touched, with its own empty profile and with no
//! network: an overlay shared by a stranger can draw, but not send anything.
//!
//! Pictures are kept in the cache and taken again when the overlay changes.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, UNIX_EPOCH};

use image::{ImageFormat, RgbaImage, imageops};

use super::{DEFAULT_FORMAT, NowPlaying, NowPlayingWriter, Timing, wall_clock_ms};

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Page size: room for overlays larger than the usual 600 x 200.
const PAGE: (u32, u32) = (1280, 720);
/// Time the page runs before the picture, so entrances finish. It is real
/// time: with the browser's simulated one, animations are often caught
/// half way.
const SETTLE: Duration = Duration::from_secs(4);
/// Host of the hidden image that keeps the page loading for `SETTLE`; the
/// browser takes the picture once everything has loaded.
const SETTLE_HOST: &str = "save-point-settle.invalid";
/// A browser that takes longer is closed.
const TIMEOUT: Duration = Duration::from_secs(40);
/// Widest picture kept.
const MAX_WIDTH: u32 = 1_200;
/// Alpha from which a pixel counts as drawn, and the margin kept around.
const MIN_ALPHA: u8 = 8;
const MARGIN: u32 = 12;
/// Files next to the overlay that go with its copy (pictures, fonts).
const MAX_FILES: usize = 300;
const MAX_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShotError {
    /// None of the known browsers is installed.
    NoBrowser,
    /// The overlay drew nothing.
    Blank,
    Failed(String),
}

impl From<std::io::Error> for ShotError {
    fn from(e: std::io::Error) -> Self {
        Self::Failed(e.to_string())
    }
}

/// Where the picture of `overlay` is kept. The name changes with the
/// overlay's date and size. `None` when the overlay cannot be read.
pub fn shot_path(overlay: &Path, cache: &Path) -> Option<PathBuf> {
    let meta = std::fs::metadata(overlay).ok()?;
    let modified = meta
        .modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    Some(cache.join(format!(
        "{}-{modified:x}-{:x}.png",
        shot_prefix(overlay),
        meta.len()
    )))
}

/// The part of the name that only depends on which overlay it is.
fn shot_prefix(overlay: &Path) -> String {
    let mut hasher = DefaultHasher::new();
    overlay.hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

/// Takes the picture of `overlay` showing `song` and returns its path in
/// `cache`. Blocks for a few seconds: call it from a worker thread, one at
/// a time per `cache`.
pub fn take_shot(overlay: &Path, cache: &Path, song: &NowPlaying) -> Result<PathBuf, ShotError> {
    let browser = find_browser().ok_or(ShotError::NoBrowser)?;
    let dest = shot_path(overlay, cache)
        .ok_or_else(|| ShotError::Failed(format!("cannot read {}", overlay.display())))?;
    let work = cache.join("work");
    let _ = std::fs::remove_dir_all(&work);
    let result = shoot(&browser, overlay, &work, song);
    // The browser may hold its profile for a moment; the next picture
    // clears what is left.
    let _ = std::fs::remove_dir_all(&work);
    let picture = result?;

    remove_old(cache, &shot_prefix(overlay));
    picture
        .save_with_format(&dest, ImageFormat::Png)
        .map_err(|e| ShotError::Failed(e.to_string()))?;
    Ok(dest)
}

fn shoot(
    browser: &Path,
    overlay: &Path,
    work: &Path,
    song: &NowPlaying,
) -> Result<RgbaImage, ShotError> {
    let page = work.join("page");
    std::fs::create_dir_all(&page)?;
    if let Some(folder) = overlay.parent() {
        let mut left = (MAX_FILES, MAX_BYTES);
        copy_assets(folder, &page, &mut left);
    }
    let mut html = std::fs::read(overlay)?;
    html.extend_from_slice(
        format!("\n<img src=\"http://{SETTLE_HOST}/\" alt=\"\" style=\"display:none\">\n")
            .as_bytes(),
    );
    std::fs::write(page.join("overlay.html"), html)?;
    // After the assets: replaces the live song files with the sample.
    NowPlayingWriter::new(page.clone())
        .write(
            Some(song),
            DEFAULT_FORMAT,
            Some(&Timing {
                position_ms: 72_000,
                duration_ms: Some(192_000),
                playing: true,
                at_ms: wall_clock_ms(),
            }),
        )
        .map_err(|e| ShotError::Failed(e.to_string()))?;

    let shot = work.join("shot.png");
    let gate = Gate::open()?;
    let mut command = Command::new(browser);
    command
        .args(browser_args(&work.join("profile"), &shot, gate.port))
        .arg(file_url(&page.join("overlay.html")))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = command.spawn()?;
    let started = Instant::now();
    loop {
        if child.try_wait()?.is_some() {
            break;
        }
        if started.elapsed() > TIMEOUT {
            let _ = child.kill();
            let _ = child.wait();
            return Err(ShotError::Failed("the browser took too long".into()));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let picture = image::open(&shot)
        .map_err(|_| ShotError::Failed("the browser gave no picture".into()))?
        .into_rgba8();
    trim(&picture).ok_or(ShotError::Blank)
}

fn browser_args(profile: &Path, shot: &Path, proxy_port: u16) -> Vec<String> {
    let mut args: Vec<String> = [
        "--headless=new",
        // The overlay reads nowplaying.json next to it, as in OBS.
        "--allow-file-access-from-files",
        // No network: every request goes to `Gate`, which refuses it.
        "--proxy-bypass-list=<-loopback>",
        "--host-resolver-rules=MAP * ~NOTFOUND , EXCLUDE 127.0.0.1",
        "--force-webrtc-ip-handling-policy=disable_non_proxied_udp",
        "--disable-background-networking",
        "--disable-component-update",
        "--disable-default-apps",
        "--disable-extensions",
        "--disable-sync",
        "--no-default-browser-check",
        "--no-first-run",
        "--hide-scrollbars",
        "--mute-audio",
        "--default-background-color=00000000",
    ]
    .map(str::to_owned)
    .to_vec();
    args.push(format!("--window-size={},{}", PAGE.0, PAGE.1));
    args.push(format!("--proxy-server=http://127.0.0.1:{proxy_port}"));
    args.push(format!("--user-data-dir={}", profile.display()));
    args.push(format!("--screenshot={}", shot.display()));
    args
}

/// The proxy the browser is given: it forwards nothing. It answers the
/// hidden image after `SETTLE` and refuses anything else at once. Closed
/// when dropped.
struct Gate {
    port: u16,
    closed: Arc<AtomicBool>,
}

impl Gate {
    fn open() -> std::io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let port = listener.local_addr()?.port();
        let closed = Arc::new(AtomicBool::new(false));
        let stop = closed.clone();
        std::thread::Builder::new()
            .name("obs-preview-gate".into())
            .spawn(move || {
                for stream in listener.incoming() {
                    if stop.load(Ordering::Relaxed) {
                        break;
                    }
                    let Ok(stream) = stream else { continue };
                    // Without a thread the request is dropped: refused too.
                    let _ = std::thread::Builder::new()
                        .name("obs-preview-gate".into())
                        .spawn(move || refuse(stream));
                }
            })?;
        Ok(Self { port, closed })
    }
}

impl Drop for Gate {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::Relaxed);
        // Wakes the listener so it sees the flag.
        let _ = TcpStream::connect((Ipv4Addr::LOCALHOST, self.port));
    }
}

fn refuse(mut stream: TcpStream) {
    let _ = stream.set_read_timeout(Some(SETTLE));
    let mut request = [0; 1024];
    let read = stream.read(&mut request).unwrap_or(0);
    if String::from_utf8_lossy(&request[..read]).contains(SETTLE_HOST) {
        std::thread::sleep(SETTLE);
    }
    let _ = stream
        .write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
}

/// Copies what an overlay may use from its folder. Other overlays, links
/// and anything over the limits are left out: a picture with a part missing
/// beats no picture.
fn copy_assets(from: &Path, to: &Path, left: &mut (usize, u64)) {
    let Ok(entries) = std::fs::read_dir(from) else {
        return;
    };
    for entry in entries.flatten() {
        let (Ok(kind), Ok(meta)) = (entry.file_type(), entry.metadata()) else {
            continue;
        };
        let target = to.join(entry.file_name());
        if kind.is_dir() {
            if left.0 > 0 && std::fs::create_dir_all(&target).is_ok() {
                left.0 -= 1;
                copy_assets(&entry.path(), &target, left);
            }
        } else if kind.is_file() {
            let page = entry
                .path()
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("html"));
            if page || left.0 == 0 || meta.len() > left.1 {
                continue;
            }
            left.0 -= 1;
            left.1 -= meta.len();
            let _ = std::fs::copy(entry.path(), target);
        }
    }
}

/// Cuts the empty space around what was drawn; `None` when nothing was.
fn trim(picture: &RgbaImage) -> Option<RgbaImage> {
    let (mut left, mut top, mut right, mut bottom) = (u32::MAX, u32::MAX, 0, 0);
    for (x, y, pixel) in picture.enumerate_pixels() {
        if pixel[3] >= MIN_ALPHA {
            left = left.min(x);
            top = top.min(y);
            right = right.max(x);
            bottom = bottom.max(y);
        }
    }
    if left == u32::MAX {
        return None;
    }
    let left = left.saturating_sub(MARGIN);
    let top = top.saturating_sub(MARGIN);
    let width = (right + 1 + MARGIN).min(picture.width()) - left;
    let height = (bottom + 1 + MARGIN).min(picture.height()) - top;
    let cut = imageops::crop_imm(picture, left, top, width, height).to_image();
    if width <= MAX_WIDTH {
        return Some(cut);
    }
    let scaled = (u64::from(height) * u64::from(MAX_WIDTH) / u64::from(width)).max(1) as u32;
    Some(imageops::resize(
        &cut,
        MAX_WIDTH,
        scaled,
        imageops::FilterType::Triangle,
    ))
}

/// Earlier pictures of the same overlay.
fn remove_old(cache: &Path, prefix: &str) {
    for entry in std::fs::read_dir(cache).into_iter().flatten().flatten() {
        if entry.file_name().to_string_lossy().starts_with(prefix) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// `file:` address of an absolute path.
fn file_url(path: &Path) -> String {
    let mut url = String::from("file:///");
    let text = path.to_string_lossy().replace('\\', "/");
    for byte in text.trim_start_matches('/').bytes() {
        if byte.is_ascii_alphanumeric() || b"/:-_.~".contains(&byte) {
            url.push(byte as char);
        } else {
            url.push_str(&format!("%{byte:02X}"));
        }
    }
    url
}

/// An installed browser that can take pictures, by full path.
#[cfg(windows)]
fn find_browser() -> Option<PathBuf> {
    const BROWSERS: [&str; 3] = [
        r"Microsoft\Edge\Application\msedge.exe",
        r"Google\Chrome\Application\chrome.exe",
        r"BraveSoftware\Brave-Browser\Application\brave.exe",
    ];
    let roots: Vec<PathBuf> = ["ProgramFiles(x86)", "ProgramFiles", "LOCALAPPDATA"]
        .into_iter()
        .filter_map(std::env::var_os)
        .map(PathBuf::from)
        .collect();
    BROWSERS
        .iter()
        .flat_map(|browser| roots.iter().map(move |root| root.join(browser)))
        .find(|path| path.is_file())
}

#[cfg(not(windows))]
fn find_browser() -> Option<PathBuf> {
    ["chromium", "google-chrome", "brave-browser"]
        .iter()
        .map(|name| Path::new("/usr/bin").join(name))
        .find(|path| path.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir()
            .join("music-core-tests")
            .join(format!("shot-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn trims_to_what_was_drawn() {
        assert!(trim(&RgbaImage::new(50, 50)).is_none());
        let mut picture = RgbaImage::new(200, 100);
        picture.put_pixel(50, 40, image::Rgba([1, 2, 3, 255]));
        picture.put_pixel(59, 44, image::Rgba([1, 2, 3, 255]));
        let cut = trim(&picture).expect("drawn");
        assert_eq!(cut.dimensions(), (10 + 2 * MARGIN, 5 + 2 * MARGIN));
        // The margin stops at the edges, and wide pages are scaled down.
        let wide = RgbaImage::from_pixel(2_400, 400, image::Rgba([9, 9, 9, 255]));
        assert_eq!(trim(&wide).expect("drawn").dimensions(), (MAX_WIDTH, 200));
    }

    #[test]
    fn addresses_escape_what_a_url_cannot_hold() {
        assert_eq!(
            file_url(Path::new(r"C:\Save Point\ñ#1.html")),
            "file:///C:/Save%20Point/%C3%B1%231.html"
        );
    }

    #[test]
    fn picture_names_follow_the_overlay() {
        let dir = temp_dir("names");
        let overlay = dir.join("widget-x.html");
        assert!(shot_path(&overlay, &dir).is_none());
        std::fs::write(&overlay, "one").expect("write");
        let first = shot_path(&overlay, &dir).expect("path");
        std::fs::write(&overlay, "longer").expect("write");
        let second = shot_path(&overlay, &dir).expect("path");
        assert_ne!(first, second);
        std::fs::write(&first, "old").expect("write");
        remove_old(&dir, &shot_prefix(&overlay));
        assert!(!first.exists() && overlay.exists());
    }

    #[test]
    fn the_copy_leaves_other_overlays_out() {
        let (from, to) = (temp_dir("from"), temp_dir("to"));
        std::fs::create_dir(from.join("img")).expect("dir");
        for name in ["other.html", "style.css", "img/a.png"] {
            std::fs::write(from.join(name), "x").expect("write");
        }
        copy_assets(&from, &to, &mut (MAX_FILES, MAX_BYTES));
        assert!(to.join("style.css").exists() && to.join("img/a.png").exists());
        assert!(!to.join("other.html").exists());
    }

    /// Needs a browser: `cargo test -p music-core shot -- --ignored`.
    #[test]
    #[ignore = "starts an installed browser"]
    fn takes_a_picture_without_network() {
        let (folder, cache) = (temp_dir("live"), temp_dir("cache"));
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        listener.set_nonblocking(true).expect("nonblocking");
        let port = listener.local_addr().expect("address").port();
        let html = format!(
            "<body style='margin:0;background:transparent'><div id=b style='width:300px;height:100px'></div>
            <script>fetch('http://127.0.0.1:{port}/').catch(()=>0);
            fetch('nowplaying.json').then(r=>r.json()).then(j=>{{
              if (j.title === 'Song') setTimeout(() => {{
                b.style.transition = 'background 500ms'; b.style.background = '#0f0'; }}, 1500); }});</script>"
        );
        let overlay = folder.join("my overlay.html");
        std::fs::write(&overlay, html).expect("write");
        let song = NowPlaying {
            title: "Song".into(),
            ..NowPlaying::default()
        };
        let shot = take_shot(&overlay, &cache, &song).expect("picture");
        let picture = image::open(shot).expect("open").into_rgba8();
        assert_eq!(picture.dimensions(), (300 + MARGIN, 100 + MARGIN));
        assert_eq!(picture.get_pixel(50, 50).0, [0, 255, 0, 255]);
        assert!(listener.accept().is_err(), "the page reached the network");
    }
}
