//! "Now playing" files for streaming software such as OBS.
//!
//! When the current song changes, a small set of files is rewritten in a
//! folder the user picks:
//!
//! - `nowplaying.txt`: one formatted line ("Title — Artist"), for a text
//!   source that reads from a file;
//! - `title.txt`, `artist.txt`, `album.txt`: one field each;
//! - `cover.png`: the album cover, or a transparent pixel when there is none;
//! - `nowplaying.json`: everything above plus playback timing and a change
//!   stamp, read by the bundled overlays (`widget*.html`);
//! - `sound.json` (opt-in): how loud the music is overall and in eight
//!   bands, rewritten many times a second while a song plays, for overlays
//!   that draw an equalizer. The caller runs the timer; see
//!   [`NowPlayingWriter::write_sound`].
//!
//! The overlays and `AGENTS.md`, the rules an AI agent (or a person)
//! follows to restyle them, live in the same folder. By default it is `obs`
//! next to the program, where the installer also puts them, so OBS can
//! point at a fixed, known path.
//!
//! Every file is replaced atomically (temporary file + rename), so a reader
//! never sees half a file. The writer starts no threads and does not touch
//! the network: the caller decides when to write. For OBS on another PC,
//! [`server`] can serve the folder; it is off unless the user turns it on.

pub mod server;
pub mod shot;

use std::fmt::Write as _;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use image::{ImageFormat, ImageReader, Limits, RgbaImage};

use crate::audio::levels::SoundStats;
use crate::error::{CoreError, Result};

/// Default layout of `nowplaying.txt`.
pub const DEFAULT_FORMAT: &str = "{title} — {artist}";

/// Name of the default output folder, next to the program.
pub const DEFAULT_FOLDER: &str = "obs";

/// File names written into the output folder.
pub const LINE_FILE: &str = "nowplaying.txt";
pub const TITLE_FILE: &str = "title.txt";
pub const ARTIST_FILE: &str = "artist.txt";
pub const ALBUM_FILE: &str = "album.txt";
pub const COVER_FILE: &str = "cover.png";
pub const JSON_FILE: &str = "nowplaying.json";
pub const SOUND_FILE: &str = "sound.json";
pub const WIDGET_FILE: &str = "widget.html";
pub const AGENT_GUIDE_FILE: &str = "AGENTS.md";

/// Default overlay for an OBS Browser Source ("Local file"), in the
/// player's Music Room colors. It polls `nowplaying.json` and animates when
/// the song changes.
pub const WIDGET_HTML: &str = include_str!("widget.html");

/// Every bundled overlay: file name and contents. Each file is standalone
/// (same script, its own markup and styles), so one can be copied and
/// restyled without touching the others.
pub const WIDGETS: &[(&str, &str)] = &[
    (WIDGET_FILE, WIDGET_HTML),
    ("widget-glass.html", include_str!("widget-glass.html")),
    ("widget-vinyl.html", include_str!("widget-vinyl.html")),
    ("widget-pixel.html", include_str!("widget-pixel.html")),
];

/// Rules for restyling the overlays: the data contract, the hooks the
/// script fills and what must not change. Rewritten by the player so it
/// always matches the files it writes.
pub const AGENT_GUIDE: &str = include_str!("widget-guide.md");

/// Attempts at replacing a file another program holds open for a moment
/// (OBS reads these files every second).
const RENAME_ATTEMPTS: u32 = 4;
const RENAME_RETRY_DELAY: Duration = Duration::from_millis(50);
/// `sound.json` is retried only briefly while a song plays: a reader holds
/// it for a moment many times a second, and the next write comes a few tens
/// of milliseconds later anyway. The last write (silence) is retried like
/// the other files.
const SOUND_RENAME_ATTEMPTS: u32 = 3;
const SOUND_RETRY_DELAY: Duration = Duration::from_millis(5);

/// Largest decoded allocation accepted when converting a cover.
const MAX_COVER_DECODE_BYTES: u64 = 64 * 1024 * 1024;

/// What is shown on stream.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct NowPlaying {
    pub title: String,
    pub artist: Option<String>,
    pub album: Option<String>,
    /// Cover image (any format the `image` crate decodes: the library keeps
    /// JPEG thumbnails).
    pub cover: Option<PathBuf>,
}

/// Where playback is, for the overlay's progress bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Timing {
    /// Position when sampled.
    pub position_ms: u64,
    /// Song length, when known.
    pub duration_ms: Option<u64>,
    /// Whether the position moves (playing) or stays (paused).
    pub playing: bool,
    /// Wall clock (milliseconds since the Unix epoch) at the sample, so a
    /// reader can move the position on by itself between writes.
    pub at_ms: u64,
}

/// Milliseconds since the Unix epoch, as `Timing::at_ms` expects.
pub fn wall_clock_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

/// Fills `{title}`, `{artist}` and `{album}` in `format`.
///
/// Separators next to a missing field are dropped, so
/// `"{title} — {artist}"` gives just the title when the artist is unknown.
/// Unknown placeholders are kept as typed.
pub fn format_line(format: &str, now: &NowPlaying) -> String {
    let format = if format.trim().is_empty() {
        DEFAULT_FORMAT
    } else {
        format
    };
    let field = |name: &str| -> Option<&str> {
        match name {
            "title" => Some(now.title.as_str()),
            "artist" => Some(now.artist.as_deref().unwrap_or_default()),
            "album" => Some(now.album.as_deref().unwrap_or_default()),
            _ => None,
        }
    };

    // Split into literal text and fields, then drop the text that only
    // separates an empty field from its neighbour.
    enum Piece<'a> {
        Text(&'a str),
        Field(&'a str),
    }
    let mut pieces = Vec::new();
    let mut rest = format;
    while let Some(start) = rest.find('{') {
        let Some(len) = rest[start..].find('}') else {
            break;
        };
        let name = &rest[start + 1..start + len];
        match field(name) {
            Some(value) => {
                if start > 0 {
                    pieces.push(Piece::Text(&rest[..start]));
                }
                pieces.push(Piece::Field(value.trim()));
            }
            None => pieces.push(Piece::Text(&rest[..start + len + 1])),
        }
        rest = &rest[start + len + 1..];
    }
    if !rest.is_empty() {
        pieces.push(Piece::Text(rest));
    }

    let mut out = String::new();
    let mut pending_text = String::new();
    let mut have_field = false;
    let mut last_empty = false;
    for piece in pieces {
        match piece {
            Piece::Text(text) => pending_text.push_str(text),
            Piece::Field("") => {
                // A separator before an empty field goes away with it.
                if have_field {
                    pending_text.clear();
                }
                last_empty = true;
            }
            Piece::Field(value) => {
                // A separator after an empty field (and nothing before it)
                // goes away too.
                if !have_field && last_empty {
                    pending_text.clear();
                }
                out.push_str(&pending_text);
                pending_text.clear();
                out.push_str(value);
                have_field = true;
                last_empty = false;
            }
        }
    }
    if !last_empty || !have_field {
        out.push_str(&pending_text);
    }
    out.trim().to_owned()
}

/// Writes the "now playing" files into one folder.
#[derive(Debug)]
pub struct NowPlayingWriter {
    folder: PathBuf,
    /// Cover source written last and whether it converted, to skip
    /// re-encoding the same image on every pause or resume.
    last_cover: Option<(Option<PathBuf>, bool)>,
    last_stamp: u64,
    /// Whether `sound.json` is written while a song plays (said in
    /// `nowplaying.json`, so overlays read it only then).
    sound: bool,
}

impl NowPlayingWriter {
    pub fn new(folder: PathBuf) -> Self {
        Self {
            folder,
            last_cover: None,
            last_stamp: 0,
            sound: false,
        }
    }

    /// Says in the next `nowplaying.json` whether `sound.json` is kept up
    /// to date while a song plays. Writes nothing by itself.
    pub fn set_sound(&mut self, on: bool) {
        self.sound = on;
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// Writes `now` (or empty files when `None`: nothing playing, or hidden
    /// while paused). `format` lays out `nowplaying.txt`; `timing` feeds the
    /// overlay's progress bar.
    pub fn write(
        &mut self,
        now: Option<&NowPlaying>,
        format: &str,
        timing: Option<&Timing>,
    ) -> Result<()> {
        std::fs::create_dir_all(&self.folder).map_err(|e| CoreError::io(&self.folder, e))?;

        let cover = now.and_then(|n| n.cover.clone());
        let has_cover = match &self.last_cover {
            Some((last, converted)) if *last == cover && self.folder.join(COVER_FILE).is_file() => {
                *converted
            }
            _ => {
                let converted = self.write_cover(cover.as_deref())?;
                self.last_cover = Some((cover, converted));
                converted
            }
        };

        let empty = NowPlaying::default();
        let shown = now.unwrap_or(&empty);
        let line = now.map(|n| format_line(format, n)).unwrap_or_default();
        let artist = shown.artist.as_deref().unwrap_or_default();
        let album = shown.album.as_deref().unwrap_or_default();
        self.replace(TITLE_FILE, shown.title.as_bytes())?;
        self.replace(ARTIST_FILE, artist.as_bytes())?;
        self.replace(ALBUM_FILE, album.as_bytes())?;
        self.replace(LINE_FILE, line.as_bytes())?;

        let stamp = self.next_stamp();
        let json = state_json(now, &line, has_cover, timing, self.sound, stamp);
        self.replace(JSON_FILE, json.as_bytes())
    }

    /// Writes `sound.json`: the statistics of the sound playing now, or
    /// silence with `playing` off (the last write when playback pauses or
    /// stops). Called many times a second, so while playing it waits at
    /// most 10 ms for a file another program holds; then that write is
    /// skipped and the error returned. The silence is retried like the other
    /// files, as nothing follows it.
    pub fn write_sound(&self, stats: &SoundStats, playing: bool) -> Result<()> {
        let silence = SoundStats::default();
        let stats = if playing { stats } else { &silence };
        let json = sound_json(stats, playing, wall_clock_ms());
        replace_file_with(
            &self.folder.join(SOUND_FILE),
            json.as_bytes(),
            if playing {
                (SOUND_RENAME_ATTEMPTS, SOUND_RETRY_DELAY)
            } else {
                (RENAME_ATTEMPTS, RENAME_RETRY_DELAY)
            },
        )
    }

    /// Writes each bundled overlay that is missing (an existing one may
    /// hold the user's own edits), or all of them when `overwrite` is set,
    /// and refreshes `AGENTS.md`. Returns how many overlays were written.
    pub fn install_widgets(&self, overwrite: bool) -> Result<usize> {
        std::fs::create_dir_all(&self.folder).map_err(|e| CoreError::io(&self.folder, e))?;
        let mut written = 0;
        for (name, html) in WIDGETS {
            if overwrite || !self.folder.join(name).exists() {
                self.replace(name, html.as_bytes())?;
                written += 1;
            }
        }
        let guide = self.folder.join(AGENT_GUIDE_FILE);
        if std::fs::read_to_string(&guide).ok().as_deref() != Some(AGENT_GUIDE) {
            self.replace(AGENT_GUIDE_FILE, AGENT_GUIDE.as_bytes())?;
        }
        Ok(written)
    }

    /// Converts `source` to PNG as `cover.png`; with no usable source,
    /// writes a transparent pixel so image sources show nothing.
    fn write_cover(&self, source: Option<&Path>) -> Result<bool> {
        let converted = source.and_then(|path| match encode_png(path) {
            Ok(bytes) => Some(bytes),
            Err(e) => {
                log::warn!("cannot convert cover {}: {e}", path.display());
                None
            }
        });
        let has_cover = converted.is_some();
        let bytes = match converted {
            Some(bytes) => bytes,
            None => transparent_png(),
        };
        self.replace(COVER_FILE, &bytes)?;
        Ok(has_cover)
    }

    /// A stamp that grows with every write, even across restarts (wall
    /// clock in milliseconds, bumped when the clock did not move).
    fn next_stamp(&mut self) -> u64 {
        let now = wall_clock_ms();
        self.last_stamp = now.max(self.last_stamp + 1);
        self.last_stamp
    }

    fn replace(&self, name: &str, bytes: &[u8]) -> Result<()> {
        replace_file(&self.folder.join(name), bytes)
    }
}

/// The user's own overlays in `folder`: every `.html` file that is not a
/// bundled one, in alphabetical order. Empty when the folder is missing.
pub fn own_widgets(folder: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .flatten()
        .filter(|entry| entry.path().is_file())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| name.to_ascii_lowercase().ends_with(".html"))
        .filter(|name| {
            !WIDGETS
                .iter()
                .any(|(bundled, _)| bundled.eq_ignore_ascii_case(name))
        })
        .collect();
    names.sort_by_key(|name| name.to_lowercase());
    names
}

/// Default output folder: `obs` next to the program when it can be written
/// (per-user install under `%LOCALAPPDATA%`, or a portable copy), else
/// `obs` in the app's data folder (e.g. a program under `Program Files`).
pub fn default_folder(exe_dir: Option<&Path>, data_dir: &Path) -> PathBuf {
    exe_dir
        .map(|dir| dir.join(DEFAULT_FOLDER))
        .filter(|folder| is_writable(folder))
        .unwrap_or_else(|| data_dir.join(DEFAULT_FOLDER))
}

/// True when files can be created in `folder` (created if missing).
fn is_writable(folder: &Path) -> bool {
    if std::fs::create_dir_all(folder).is_err() {
        return false;
    }
    let probe = folder.join(".write-test");
    let writable = std::fs::write(&probe, b"").is_ok();
    let _ = std::fs::remove_file(&probe);
    writable
}

/// Replaces `path` atomically, retrying briefly when another program has
/// the file open (Windows refuses the rename then).
pub fn replace_file(path: &Path, bytes: &[u8]) -> Result<()> {
    replace_file_with(path, bytes, (RENAME_ATTEMPTS, RENAME_RETRY_DELAY))
}

/// [`replace_file`] with its own number of attempts and wait between them.
fn replace_file_with(path: &Path, bytes: &[u8], (attempts, delay): (u32, Duration)) -> Result<()> {
    let mut temp_name = path.file_name().unwrap_or_default().to_os_string();
    temp_name.push(".tmp");
    let temp = path.with_file_name(temp_name);
    std::fs::write(&temp, bytes).map_err(|e| CoreError::io(&temp, e))?;
    let mut attempt = 1;
    loop {
        match std::fs::rename(&temp, path) {
            Ok(()) => return Ok(()),
            Err(_) if attempt < attempts => {
                attempt += 1;
                std::thread::sleep(delay);
            }
            Err(e) => {
                let _ = std::fs::remove_file(&temp);
                return Err(CoreError::io(path, e));
            }
        }
    }
}

fn encode_png(source: &Path) -> std::result::Result<Vec<u8>, String> {
    let mut reader = ImageReader::open(source)
        .and_then(|r| r.with_guessed_format())
        .map_err(|e| e.to_string())?;
    let mut limits = Limits::default();
    limits.max_alloc = Some(MAX_COVER_DECODE_BYTES);
    reader.limits(limits);
    let image = reader.decode().map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut out), ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    Ok(out)
}

fn transparent_png() -> Vec<u8> {
    let mut out = Vec::new();
    // Encoding a 1x1 in-memory image cannot fail; an empty file is the
    // harmless fallback if it ever did.
    let _ = RgbaImage::new(1, 1).write_to(&mut Cursor::new(&mut out), ImageFormat::Png);
    out
}

/// The JSON read by the widget. Hand-written: four strings and a few
/// scalars do not justify a JSON dependency. Fields are documented for
/// widget authors in `AGENTS.md`.
fn state_json(
    now: Option<&NowPlaying>,
    line: &str,
    has_cover: bool,
    timing: Option<&Timing>,
    sound: bool,
    stamp: u64,
) -> String {
    let empty = NowPlaying::default();
    let shown = now.unwrap_or(&empty);
    let mut json = String::from("{");
    let _ = write!(json, "\"visible\":{}", now.is_some());
    let _ = write!(json, ",\"title\":{}", json_string(&shown.title));
    let _ = write!(
        json,
        ",\"artist\":{}",
        json_string(shown.artist.as_deref().unwrap_or_default())
    );
    let _ = write!(
        json,
        ",\"album\":{}",
        json_string(shown.album.as_deref().unwrap_or_default())
    );
    let _ = write!(json, ",\"line\":{}", json_string(line));
    let _ = write!(json, ",\"cover\":{has_cover}");
    let timing = timing.copied().unwrap_or_default();
    let _ = write!(json, ",\"playing\":{}", now.is_some() && timing.playing);
    let _ = write!(json, ",\"position_ms\":{}", timing.position_ms);
    match timing.duration_ms {
        Some(duration) => {
            let _ = write!(json, ",\"duration_ms\":{duration}");
        }
        None => json.push_str(",\"duration_ms\":null"),
    }
    let _ = write!(json, ",\"at_ms\":{}", timing.at_ms);
    let _ = write!(json, ",\"sound\":{sound}");
    let _ = write!(json, ",\"stamp\":{stamp}");
    json.push('}');
    json
}

/// The JSON in `sound.json`, about 200 bytes. Values have three decimals,
/// which is finer than any overlay can show.
fn sound_json(stats: &SoundStats, playing: bool, at_ms: u64) -> String {
    let unit = |value: f32| {
        if value.is_finite() {
            value.clamp(0.0, 1.0)
        } else {
            0.0
        }
    };
    let mut json = String::with_capacity(224);
    let _ = write!(json, "{{\"playing\":{playing}");
    for (name, value) in [
        ("level", stats.level),
        ("bass", stats.bass),
        ("mid", stats.mid),
        ("treble", stats.treble),
        ("beat", stats.beat),
    ] {
        let _ = write!(json, ",\"{name}\":{:.3}", unit(value));
    }
    json.push_str(",\"bands\":[");
    for (index, band) in stats.bands.iter().enumerate() {
        if index > 0 {
            json.push(',');
        }
        let _ = write!(json, "{:.3}", unit(*band));
    }
    let _ = write!(json, "],\"at_ms\":{at_ms}}}");
    json
}

/// Quotes and escapes `value` as a JSON string.
pub fn json_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            // Keeps "</script>" and friends inert if the JSON is ever
            // embedded in HTML.
            '<' => out.push_str("\\u003c"),
            c if u32::from(c) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir()
            .join("music-core-tests")
            .join(format!("now-playing-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    fn song(title: &str, artist: Option<&str>, album: Option<&str>) -> NowPlaying {
        NowPlaying {
            title: title.into(),
            artist: artist.map(Into::into),
            album: album.map(Into::into),
            cover: None,
        }
    }

    fn read(dir: &Path, name: &str) -> String {
        std::fs::read_to_string(dir.join(name)).expect("read")
    }

    #[test]
    fn default_format_joins_title_and_artist() {
        let now = song("Intro", Some("Band"), None);
        assert_eq!(format_line(DEFAULT_FORMAT, &now), "Intro — Band");
        assert_eq!(format_line("", &now), "Intro — Band");
    }

    #[test]
    fn separator_of_a_missing_field_is_dropped() {
        let now = song("Intro", None, None);
        assert_eq!(format_line("{title} — {artist}", &now), "Intro");
        assert_eq!(format_line("{artist} - {title}", &now), "Intro");
        assert_eq!(format_line("{title} ({album})", &now), "Intro");
        let now = song("Intro", Some("Band"), None);
        assert_eq!(
            format_line("{title} — {artist} · {album}", &now),
            "Intro — Band"
        );
        assert_eq!(
            format_line("{title} · {album} — {artist}", &now),
            "Intro — Band"
        );
    }

    #[test]
    fn literal_text_and_unknown_fields_are_kept() {
        let now = song("Intro", Some("Band"), Some("Debut"));
        assert_eq!(
            format_line("Now playing: {title} by {artist} [{album}]", &now),
            "Now playing: Intro by Band [Debut]"
        );
        assert_eq!(format_line("{title} {year}", &now), "Intro {year}");
        assert_eq!(format_line("{title} {unclosed", &now), "Intro {unclosed");
    }

    #[test]
    fn unicode_survives() {
        let now = song("夜に駆ける", Some("YOASOBI"), None);
        assert_eq!(format_line(DEFAULT_FORMAT, &now), "夜に駆ける — YOASOBI");
    }

    #[test]
    fn json_strings_are_escaped() {
        assert_eq!(json_string("a\"b\\c"), "\"a\\\"b\\\\c\"");
        assert_eq!(json_string("l1\nl2\u{1}"), "\"l1\\nl2\\u0001\"");
        assert_eq!(json_string("</script>"), "\"\\u003c/script>\"");
        assert_eq!(json_string("ñandú"), "\"ñandú\"");
    }

    #[test]
    fn writes_every_file() {
        let dir = temp_dir("write");
        let mut writer = NowPlayingWriter::new(dir.clone());
        let now = song("Intro", Some("Band"), Some("Debut"));
        writer
            .write(Some(&now), DEFAULT_FORMAT, None)
            .expect("write");
        assert_eq!(read(&dir, LINE_FILE), "Intro — Band");
        assert_eq!(read(&dir, TITLE_FILE), "Intro");
        assert_eq!(read(&dir, ARTIST_FILE), "Band");
        assert_eq!(read(&dir, ALBUM_FILE), "Debut");
        let json = read(&dir, JSON_FILE);
        assert!(json.starts_with("{\"visible\":true,\"title\":\"Intro\""));
        assert!(json.contains("\"cover\":false"));
        // No cover: a transparent pixel, still a valid PNG.
        let pixel = image::open(dir.join(COVER_FILE)).expect("png");
        assert_eq!((pixel.width(), pixel.height()), (1, 1));
        // No temporary files left behind.
        let leftovers = std::fs::read_dir(&dir)
            .expect("list")
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "tmp"))
            .count();
        assert_eq!(leftovers, 0);
    }

    #[test]
    fn nothing_playing_empties_the_text() {
        let dir = temp_dir("empty");
        let mut writer = NowPlayingWriter::new(dir.clone());
        writer
            .write(
                Some(&song("Intro", Some("Band"), None)),
                DEFAULT_FORMAT,
                None,
            )
            .expect("write");
        writer.write(None, DEFAULT_FORMAT, None).expect("write");
        assert_eq!(read(&dir, LINE_FILE), "");
        assert_eq!(read(&dir, TITLE_FILE), "");
        assert!(read(&dir, JSON_FILE).starts_with("{\"visible\":false"));
    }

    #[test]
    fn cover_is_converted_and_stamp_grows() {
        let dir = temp_dir("cover");
        let source = dir.join("thumb.jpg");
        image::RgbImage::from_pixel(8, 8, image::Rgb([200, 40, 40]))
            .save(&source)
            .expect("save jpeg");
        let mut writer = NowPlayingWriter::new(dir.join("out"));
        let mut now = song("Intro", None, None);
        now.cover = Some(source);
        writer
            .write(Some(&now), DEFAULT_FORMAT, None)
            .expect("write");
        let first = read(writer.folder(), JSON_FILE);
        assert!(first.contains("\"cover\":true"));
        let cover = image::open(writer.folder().join(COVER_FILE)).expect("png");
        assert_eq!((cover.width(), cover.height()), (8, 8));

        writer
            .write(Some(&now), DEFAULT_FORMAT, None)
            .expect("write");
        let second = read(writer.folder(), JSON_FILE);
        assert!(second.contains("\"cover\":true"));
        let stamp = |json: &str| -> u64 {
            json.rsplit("\"stamp\":")
                .next()
                .and_then(|s| s.trim_end_matches('}').parse().ok())
                .expect("stamp")
        };
        assert!(stamp(&second) > stamp(&first));
    }

    #[test]
    fn unreadable_cover_falls_back_to_transparent() {
        let dir = temp_dir("bad-cover");
        let mut writer = NowPlayingWriter::new(dir.clone());
        let mut now = song("Intro", None, None);
        now.cover = Some(dir.join("missing.jpg"));
        writer
            .write(Some(&now), DEFAULT_FORMAT, None)
            .expect("write");
        assert!(read(&dir, JSON_FILE).contains("\"cover\":false"));
        let pixel = image::open(dir.join(COVER_FILE)).expect("png");
        assert_eq!(pixel.width(), 1);
    }

    #[test]
    fn timing_is_written_for_the_progress_bar() {
        let dir = temp_dir("timing");
        let mut writer = NowPlayingWriter::new(dir.clone());
        let now = song("Intro", Some("Band"), None);
        let timing = Timing {
            position_ms: 34_000,
            duration_ms: Some(187_000),
            playing: true,
            at_ms: 1_700_000_000_000,
        };
        writer
            .write(Some(&now), DEFAULT_FORMAT, Some(&timing))
            .expect("write");
        let json = read(&dir, JSON_FILE);
        assert!(json.contains("\"playing\":true"));
        assert!(json.contains("\"position_ms\":34000"));
        assert!(json.contains("\"duration_ms\":187000"));
        assert!(json.contains("\"at_ms\":1700000000000"));

        // Nothing shown: never "playing", whatever the timing says.
        writer
            .write(None, DEFAULT_FORMAT, Some(&timing))
            .expect("write");
        let json = read(&dir, JSON_FILE);
        assert!(json.contains("\"playing\":false"));
        writer
            .write(Some(&now), DEFAULT_FORMAT, None)
            .expect("write");
        assert!(read(&dir, JSON_FILE).contains("\"duration_ms\":null"));
    }

    #[test]
    fn nowplaying_json_says_whether_sound_is_written() {
        let dir = temp_dir("sound-flag");
        let mut writer = NowPlayingWriter::new(dir.clone());
        let now = song("Intro", None, None);
        writer
            .write(Some(&now), DEFAULT_FORMAT, None)
            .expect("write");
        assert!(read(&dir, JSON_FILE).contains("\"sound\":false"));
        writer.set_sound(true);
        writer
            .write(Some(&now), DEFAULT_FORMAT, None)
            .expect("write");
        let json = read(&dir, JSON_FILE);
        assert!(json.contains("\"sound\":true"));
        // The stamp stays last.
        assert!(json.rsplit(',').next().unwrap().starts_with("\"stamp\":"));
        // Telling it is not writing it.
        assert!(!dir.join(SOUND_FILE).exists());
    }

    #[test]
    fn sound_json_holds_every_statistic() {
        let stats = SoundStats {
            level: 0.5,
            bass: 0.75,
            mid: 0.25,
            treble: 0.125,
            bands: [0.9, 0.8, 0.7, 0.6, 0.5, 0.4, 0.3, 0.2],
            beat: 1.0,
        };
        assert_eq!(
            sound_json(&stats, true, 1_700_000_000_000),
            "{\"playing\":true,\"level\":0.500,\"bass\":0.750,\"mid\":0.250,\
             \"treble\":0.125,\"beat\":1.000,\
             \"bands\":[0.900,0.800,0.700,0.600,0.500,0.400,0.300,0.200],\
             \"at_ms\":1700000000000}"
        );
    }

    #[test]
    fn sound_values_stay_between_zero_and_one() {
        let stats = SoundStats {
            level: f32::NAN,
            bass: 3.0,
            mid: -1.0,
            treble: f32::INFINITY,
            bands: [2.0; 8],
            beat: 0.0004,
        };
        let json = sound_json(&stats, true, 0);
        assert!(json.contains("\"level\":0.000"));
        assert!(json.contains("\"bass\":1.000"));
        assert!(json.contains("\"mid\":0.000"));
        assert!(json.contains("\"treble\":0.000"));
        assert!(json.contains("\"beat\":0.000"));
        assert!(json.contains("[1.000,1.000,1.000,1.000,1.000,1.000,1.000,1.000]"));
        assert!(!json.contains("NaN") && !json.contains("inf"));
    }

    #[test]
    fn sound_file_is_written_and_silenced() {
        let dir = temp_dir("sound");
        let writer = NowPlayingWriter::new(dir.clone());
        let loud = SoundStats {
            level: 0.8,
            bass: 0.9,
            mid: 0.5,
            treble: 0.3,
            bands: [0.6; 8],
            beat: 1.0,
        };
        writer.write_sound(&loud, true).expect("write");
        let json = read(&dir, SOUND_FILE);
        assert!(json.starts_with("{\"playing\":true,\"level\":0.800"));
        let at_ms = |json: &str| -> u64 {
            json.rsplit("\"at_ms\":")
                .next()
                .and_then(|s| s.trim_end_matches('}').parse().ok())
                .expect("at_ms")
        };
        assert!(at_ms(&json) > 1_600_000_000_000);

        // Paused or stopped: one write of silence, whatever the values.
        writer.write_sound(&loud, false).expect("write");
        let json = read(&dir, SOUND_FILE);
        assert!(json.starts_with("{\"playing\":false,\"level\":0.000"));
        assert!(json.contains("\"beat\":0.000"));
        assert!(json.contains("[0.000,0.000,0.000,0.000,0.000,0.000,0.000,0.000]"));
        let leftovers = std::fs::read_dir(&dir)
            .expect("list")
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "tmp"))
            .count();
        assert_eq!(leftovers, 0);
    }

    #[test]
    fn widgets_keep_user_edits_unless_restored() {
        let dir = temp_dir("widget");
        let writer = NowPlayingWriter::new(dir.clone());
        assert_eq!(
            writer.install_widgets(false).expect("install"),
            WIDGETS.len()
        );
        assert_eq!(read(&dir, WIDGET_FILE), WIDGET_HTML);
        assert_eq!(read(&dir, AGENT_GUIDE_FILE), AGENT_GUIDE);
        std::fs::write(dir.join(WIDGET_FILE), "mine").expect("edit");
        std::fs::remove_file(dir.join("widget-pixel.html")).expect("remove");
        assert_eq!(writer.install_widgets(false).expect("install"), 1);
        assert_eq!(read(&dir, WIDGET_FILE), "mine");
        assert_eq!(
            writer.install_widgets(true).expect("restore"),
            WIDGETS.len()
        );
        assert_eq!(read(&dir, WIDGET_FILE), WIDGET_HTML);
    }

    #[test]
    fn own_widgets_are_the_html_files_that_are_not_bundled() {
        let dir = temp_dir("own");
        assert!(own_widgets(&dir.join("missing")).is_empty());
        let writer = NowPlayingWriter::new(dir.clone());
        writer.install_widgets(false).expect("install");
        assert!(own_widgets(&dir).is_empty());
        for name in ["widget-neon.html", "Aurora.HTML", "neon.css"] {
            std::fs::write(dir.join(name), "x").expect("write");
        }
        std::fs::create_dir(dir.join("folder.html")).expect("dir");
        assert_eq!(own_widgets(&dir), ["Aurora.HTML", "widget-neon.html"]);
    }

    #[test]
    fn agent_guide_is_kept_current() {
        let dir = temp_dir("guide");
        let writer = NowPlayingWriter::new(dir.clone());
        std::fs::write(dir.join(AGENT_GUIDE_FILE), "old").expect("write");
        writer.install_widgets(false).expect("install");
        assert_eq!(read(&dir, AGENT_GUIDE_FILE), AGENT_GUIDE);
    }

    #[test]
    fn default_folder_prefers_the_program_folder() {
        let dir = temp_dir("default");
        let exe_dir = dir.join("install");
        let data_dir = dir.join("data");
        assert_eq!(
            default_folder(Some(&exe_dir), &data_dir),
            exe_dir.join(DEFAULT_FOLDER)
        );
        assert!(!exe_dir.join(DEFAULT_FOLDER).join(".write-test").exists());
        assert_eq!(
            default_folder(None, &data_dir),
            data_dir.join(DEFAULT_FOLDER)
        );
        // A file where the folder should be: not writable, use data.
        let blocked = dir.join("blocked");
        std::fs::create_dir_all(&blocked).expect("dir");
        std::fs::write(blocked.join(DEFAULT_FOLDER), b"x").expect("file");
        assert_eq!(
            default_folder(Some(&blocked), &data_dir),
            data_dir.join(DEFAULT_FOLDER)
        );
    }

    #[test]
    fn widgets_read_the_files_written_here() {
        for (widget, html) in WIDGETS {
            for name in [JSON_FILE, COVER_FILE] {
                assert!(html.contains(name), "{widget} does not use {name}");
            }
            for field in ["position_ms", "duration_ms", "at_ms", "playing"] {
                assert!(html.contains(field), "{widget} ignores {field}");
            }
            assert!(
                AGENT_GUIDE.contains(widget),
                "AGENTS.md does not list {widget}"
            );
            assert!(
                html.contains("width: 600px; height: 200px;"),
                "{widget} is not 600 x 200"
            );
        }
        for field in [
            "visible", "title", "artist", "album", "line", "cover", "sound", "stamp",
        ] {
            assert!(
                AGENT_GUIDE.contains(&format!("`{field}`")),
                "AGENTS.md does not document {field}"
            );
        }
    }

    #[test]
    fn sound_statistics_are_documented_and_used() {
        assert!(AGENT_GUIDE.contains(&format!("`{SOUND_FILE}`")));
        for field in [
            "playing", "level", "bass", "mid", "treble", "beat", "bands", "at_ms",
        ] {
            assert!(
                AGENT_GUIDE.contains(&format!("| `{field}` |")),
                "AGENTS.md does not document {field} in {SOUND_FILE}"
            );
        }
        for hook in [
            "--sound",
            "--sound-fps",
            "--band-0",
            "--band-7",
            "Sound core",
        ] {
            assert!(
                AGENT_GUIDE.contains(hook),
                "AGENTS.md does not explain {hook}"
            );
        }
        // Glass follows the real sound; the others keep their own motion.
        let glass = WIDGETS
            .iter()
            .find(|(name, _)| *name == "widget-glass.html")
            .map(|(_, html)| *html)
            .expect("glass");
        assert!(glass.contains(SOUND_FILE) && glass.contains("Sound core"));
        assert!(glass.contains("--sound: on;"));
    }
}
