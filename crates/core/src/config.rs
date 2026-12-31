//! User-editable configuration stored as TOML.
//!
//! Loading is forgiving: missing fields take defaults, out-of-range values are
//! clamped, and a broken file never stops the app from starting.

use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, Result};

/// Suffix of the backup written when the config file cannot be parsed.
pub const BROKEN_CONFIG_SUFFIX: &str = "bak";

/// Default playback volume (linear, 0.0..=1.0).
pub const DEFAULT_VOLUME: f32 = 0.8;

/// Root of the configuration file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Config {
    pub library: LibraryConfig,
    pub playback: PlaybackConfig,
    pub appearance: AppearanceConfig,
    pub import: ImportConfig,
    pub obs: ObsConfig,
    pub extensions: ExtensionsConfig,
    pub overlay: OverlayConfig,
    pub updates: UpdatesConfig,
}

/// Lowest overlay opacity: below it the overlay is too faint to find.
pub const MIN_OVERLAY_OPACITY: f32 = 0.2;

/// Smallest and largest overlay size, as a fraction of the skin's own size.
pub const MIN_OVERLAY_SCALE: f32 = 0.25;
pub const MAX_OVERLAY_SCALE: f32 = 2.0;

/// Shortcut that shows or hides the overlay in a new installation.
pub const DEFAULT_OVERLAY_SHORTCUT: &str = "Ctrl+Alt+O";

/// Bundled skin used when none is chosen.
pub const DEFAULT_OVERLAY_SKIN: &str = "save-point";

/// The desktop overlay: a small always-on-top window with the song that is
/// playing, drawn by a skin (a `.slint` file) the user can swap.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OverlayConfig {
    /// Shown on the desktop.
    pub visible: bool,
    /// Folder name of the skin inside the overlays folder.
    pub skin: String,
    /// Offer HTML skins too. They need WebView2 and more memory, so they
    /// are off until the user asks.
    pub html_skins: bool,
    /// Opacity of the whole overlay, `MIN_OVERLAY_OPACITY` to 1.0.
    pub opacity: f32,
    /// Size of the whole overlay compared with the skin's own size,
    /// `MIN_OVERLAY_SCALE` to `MAX_OVERLAY_SCALE`.
    pub scale: f32,
    /// Where it sits on the screen.
    pub corner: OverlayCorner,
    /// Top-left corner in physical pixels, used when `corner` is custom
    /// (the user dragged the overlay).
    pub position: Option<[i32; 2]>,
    /// Clicks go to the window underneath, so the overlay never gets in
    /// the way (it cannot be dragged meanwhile).
    pub click_through: bool,
    /// Global shortcut that shows or hides it, such as `Ctrl+Alt+O`.
    /// Empty: none.
    pub shortcut: String,
}

impl Default for OverlayConfig {
    fn default() -> Self {
        Self {
            visible: false,
            skin: DEFAULT_OVERLAY_SKIN.to_owned(),
            html_skins: false,
            opacity: 1.0,
            scale: 1.0,
            corner: OverlayCorner::default(),
            position: None,
            click_through: false,
            shortcut: DEFAULT_OVERLAY_SHORTCUT.to_owned(),
        }
    }
}

/// Screen corner the overlay snaps to, or wherever the user dragged it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum OverlayCorner {
    TopLeft,
    TopRight,
    BottomLeft,
    #[default]
    BottomRight,
    Custom,
}

/// Announcing new versions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdatesConfig {
    /// Look for a newer version when the app opens and announce it. Off:
    /// the app only looks when asked to in Settings.
    pub notify: bool,
}

impl Default for UpdatesConfig {
    fn default() -> Self {
        Self { notify: true }
    }
}

/// Where the music lives and how the library is kept up to date.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LibraryConfig {
    /// Folders scanned for audio files.
    pub folders: Vec<PathBuf>,
    /// Watch folders for changes while the app is running.
    pub watch: bool,
    /// How the Albums view lays out its albums.
    pub album_view: CollectionView,
    /// How the Artists view lays out its artists.
    pub artist_view: CollectionView,
    /// How songs without an album tag show up among the albums.
    pub albumless: AlbumlessSongs,
}

impl Default for LibraryConfig {
    fn default() -> Self {
        Self {
            folders: dirs::audio_dir().into_iter().collect(),
            watch: true,
            album_view: CollectionView::Grid,
            artist_view: CollectionView::List,
            albumless: AlbumlessSongs::Unknown,
        }
    }
}

/// Songs without an album tag are grouped per album artist. Each group is
/// shown as "Unknown album", named after the artist, or left out of the
/// album lists (the songs stay in Songs and Artists).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AlbumlessSongs {
    Unknown,
    Artist,
    Hidden,
}

/// Layout of a collection view: cover tiles or compact rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CollectionView {
    Grid,
    List,
}

/// Shortest and longest overlap between two songs, in seconds.
pub const MIN_CROSSFADE_SECS: u32 = 1;
pub const MAX_CROSSFADE_SECS: u32 = 12;

/// Overlap used when the crossfade is turned on for the first time.
pub const DEFAULT_CROSSFADE_SECS: u32 = 10;

/// Playback preferences.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlaybackConfig {
    /// Linear volume, 0.0 (mute) to 1.0 (full).
    pub volume: f32,
    /// Fade the end of a song into the start of the next one.
    pub crossfade: bool,
    /// How long both songs overlap, in seconds.
    pub crossfade_secs: u32,
}

impl PlaybackConfig {
    /// Overlap the player should use; 0 when the crossfade is off.
    pub fn active_crossfade_secs(&self) -> f64 {
        if self.crossfade {
            f64::from(self.crossfade_secs)
        } else {
            0.0
        }
    }
}

impl Default for PlaybackConfig {
    fn default() -> Self {
        Self {
            volume: DEFAULT_VOLUME,
            crossfade: false,
            crossfade_secs: DEFAULT_CROSSFADE_SECS,
        }
    }
}

/// Visual preferences. Colors themselves live in `theme.slint`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct AppearanceConfig {
    pub theme: ThemeMode,
    /// Accent color as `#rrggbb`. Empty: the theme's gold.
    pub accent: Option<String>,
    /// Color of primary buttons, sliders and switches as `#rrggbb`. Empty:
    /// follows the scheme's text color.
    pub controls: Option<String>,
    /// Interface language.
    pub language: Language,
    /// Shape of collection and song covers (now-playing covers stay square).
    pub cover_shape: CoverShape,
}

/// Shape of covers in lists and grids.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum CoverShape {
    #[default]
    Square,
    Round,
}

/// Interface language. Automatic follows the Windows display language.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Language {
    #[default]
    #[serde(rename = "auto")]
    Automatic,
    #[serde(rename = "en")]
    English,
    #[serde(rename = "es")]
    Spanish,
    /// Brazilian Portuguese.
    #[serde(rename = "pt-BR", alias = "pt")]
    Portuguese,
}

/// Available color schemes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    /// The original indigo music room. Older files saved it as `dark`.
    #[serde(rename = "default", alias = "dark")]
    Default,
    Light,
    /// Neutral graphite, the scheme of a new installation. Saved as
    /// `graphite` because `dark` already names indigo in older config files.
    #[default]
    #[serde(rename = "graphite")]
    Dark,
    Black,
}

/// Parses `#rrggbb` (or `rrggbb`, or the short `#rgb`) into RGB bytes.
pub fn parse_hex_color(text: &str) -> Option<[u8; 3]> {
    let hex = text.trim().trim_start_matches('#');
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let channel = |s: &str| u8::from_str_radix(s, 16).ok();
    match hex.len() {
        6 => Some([
            channel(&hex[0..2])?,
            channel(&hex[2..4])?,
            channel(&hex[4..6])?,
        ]),
        3 => {
            let mut out = [0u8; 3];
            for (slot, c) in out.iter_mut().zip(hex.chars()) {
                *slot = channel(&format!("{c}{c}"))?;
            }
            Some(out)
        }
        _ => None,
    }
}

/// Formats RGB bytes as lowercase `#rrggbb`.
pub fn format_hex_color([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// Importing playlists with the external yt-dlp program.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct ImportConfig {
    /// Folder for imported songs. Empty: `Imports` inside the music folder.
    pub folder: Option<PathBuf>,
    /// Explicit path to `yt-dlp`. Empty: searched automatically.
    pub ytdlp_path: Option<PathBuf>,
    /// Explicit path to `ffmpeg`. Empty: searched automatically.
    pub ffmpeg_path: Option<PathBuf>,
}

/// Name of the default import folder inside the user's music folder.
pub const DEFAULT_IMPORT_FOLDER: &str = "Imports";

impl ImportConfig {
    /// Where imported songs go.
    pub fn resolved_folder(&self) -> Option<PathBuf> {
        self.folder
            .clone()
            .filter(|folder| !folder.as_os_str().is_empty())
            .or_else(|| {
                dirs::audio_dir()
                    .or_else(dirs::home_dir)
                    .map(|dir| dir.join(DEFAULT_IMPORT_FOLDER))
            })
    }
}

/// "Now playing" files for OBS (see [`crate::now_playing`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ObsConfig {
    /// Write the files whenever the song changes. On by default: it costs
    /// one sleeping thread and a few small files per song.
    pub enabled: bool,
    /// Output folder. Empty: `obs` next to the program (see
    /// [`crate::now_playing::default_folder`]).
    pub folder: Option<PathBuf>,
    /// Layout of `nowplaying.txt` with `{title}`, `{artist}`, `{album}`.
    pub format: String,
    /// Empty the files while playback is paused, not only when it stops.
    pub hide_when_paused: bool,
    /// Keep `sound.json` (sound statistics) up to date while a song plays,
    /// for overlays that draw an equalizer. Off by default: it measures the
    /// sound and rewrites a small file many times a second.
    pub sound_data: bool,
    /// Serve the folder to the local network, for OBS on another PC. Off by
    /// default: no port is open.
    pub network: bool,
    /// Port used for that.
    pub port: u16,
    /// This PC's address the user picked, when it is in several networks.
    pub address: Option<Ipv4Addr>,
    /// Overlay file whose path Settings shows, to paste into OBS.
    pub style: String,
}

impl Default for ObsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            folder: None,
            format: crate::now_playing::DEFAULT_FORMAT.to_owned(),
            hide_when_paused: false,
            sound_data: false,
            network: false,
            port: crate::now_playing::server::DEFAULT_PORT,
            address: None,
            style: crate::now_playing::WIDGET_FILE.to_owned(),
        }
    }
}

/// Longest accepted `nowplaying.txt` layout, in characters.
pub const MAX_OBS_FORMAT_CHARS: usize = 200;

impl ObsConfig {
    /// Where the files go: the chosen folder, else `default`.
    pub fn resolved_folder(&self, default: &Path) -> PathBuf {
        self.folder
            .clone()
            .filter(|folder| !folder.as_os_str().is_empty())
            .unwrap_or_else(|| default.to_path_buf())
    }
}

/// Optional, experimental modules. All disabled by default.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct ExtensionsConfig {
    /// Fix tags and covers via audio fingerprinting (AcoustID + MusicBrainz).
    pub metadata_enrichment: bool,
    /// Natural-language search backed by a small local model.
    pub natural_language_search: bool,
}

/// Result of a forgiving load: the config to use plus an optional warning
/// describing why defaults were used instead of the file contents.
#[derive(Debug)]
pub struct LoadOutcome {
    pub config: Config,
    pub warning: Option<CoreError>,
}

impl Config {
    /// Parses a config from TOML text and sanitizes its values.
    pub fn from_toml_str(text: &str, origin: &Path) -> Result<Self> {
        let mut config: Config = toml::from_str(text).map_err(|e| CoreError::ConfigParse {
            path: origin.to_path_buf(),
            message: e.to_string(),
        })?;
        config.sanitize();
        Ok(config)
    }

    /// Serializes the config as pretty TOML.
    pub fn to_toml_string(&self) -> Result<String> {
        toml::to_string_pretty(self).map_err(|e| CoreError::ConfigSerialize(e.to_string()))
    }

    /// Loads the config strictly. A missing file yields the defaults.
    pub fn load(path: &Path) -> Result<Self> {
        match std::fs::read_to_string(path) {
            Ok(text) => Self::from_toml_str(&text, path),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(CoreError::io(path, e)),
        }
    }

    /// Loads the config, falling back to defaults on any error.
    ///
    /// When the file exists but cannot be parsed, a copy is kept next to it
    /// (`config.toml.bak`) so a later save never destroys the user's edits.
    pub fn load_or_default(path: &Path) -> LoadOutcome {
        match Self::load(path) {
            Ok(config) => LoadOutcome {
                config,
                warning: None,
            },
            Err(error) => {
                if matches!(error, CoreError::ConfigParse { .. }) {
                    let backup = backup_path(path);
                    if let Err(e) = std::fs::copy(path, &backup) {
                        log::warn!(
                            "could not back up broken config to {}: {e}",
                            backup.display()
                        );
                    }
                }
                LoadOutcome {
                    config: Self::default(),
                    warning: Some(error),
                }
            }
        }
    }

    /// Writes the config atomically (temp file + rename), creating parent
    /// directories when needed.
    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| CoreError::io(parent, e))?;
        }
        let text = self.to_toml_string()?;
        let temp = path.with_extension("toml.tmp");
        std::fs::write(&temp, text).map_err(|e| CoreError::io(&temp, e))?;
        std::fs::rename(&temp, path).map_err(|e| CoreError::io(path, e))
    }

    /// Clamps or replaces values that would be invalid at runtime.
    pub fn sanitize(&mut self) {
        let volume = self.playback.volume;
        self.playback.volume = if volume.is_finite() {
            volume.clamp(0.0, 1.0)
        } else {
            DEFAULT_VOLUME
        };
        let format = self.obs.format.trim();
        self.obs.format = if format.is_empty() {
            crate::now_playing::DEFAULT_FORMAT.to_owned()
        } else {
            format.chars().take(MAX_OBS_FORMAT_CHARS).collect()
        };
        if self.obs.port == 0 {
            self.obs.port = crate::now_playing::server::DEFAULT_PORT;
        }
        self.playback.crossfade_secs = self
            .playback
            .crossfade_secs
            .clamp(MIN_CROSSFADE_SECS, MAX_CROSSFADE_SECS);
        // Unreadable colors fall back to the theme's own.
        for color in [&mut self.appearance.accent, &mut self.appearance.controls] {
            *color = color
                .as_deref()
                .and_then(parse_hex_color)
                .map(format_hex_color);
        }
        let overlay = &mut self.overlay;
        overlay.opacity = if overlay.opacity.is_finite() {
            overlay.opacity.clamp(MIN_OVERLAY_OPACITY, 1.0)
        } else {
            1.0
        };
        overlay.scale = if overlay.scale.is_finite() {
            overlay.scale.clamp(MIN_OVERLAY_SCALE, MAX_OVERLAY_SCALE)
        } else {
            1.0
        };
        // A skin is a folder right inside the overlays folder, never a path.
        let skin = overlay.skin.trim();
        overlay.skin =
            if skin.is_empty() || skin.contains(['/', '\\', ':']) || skin.starts_with('.') {
                DEFAULT_OVERLAY_SKIN.to_owned()
            } else {
                skin.to_owned()
            };
        if overlay.corner == OverlayCorner::Custom && overlay.position.is_none() {
            overlay.corner = OverlayCorner::default();
        }
        overlay.shortcut = overlay.shortcut.trim().to_owned();
        let mut seen = std::collections::HashSet::new();
        self.library
            .folders
            .retain(|folder| !folder.as_os_str().is_empty() && seen.insert(folder.clone()));
    }
}

fn backup_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".");
    name.push(BROKEN_CONFIG_SUFFIX);
    path.with_file_name(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::temp_dir;

    #[test]
    fn empty_file_gives_defaults() {
        let config = Config::from_toml_str("", Path::new("x.toml")).expect("parse");
        assert_eq!(config, Config::default());
    }

    #[test]
    fn partial_file_keeps_other_defaults() {
        let text = "[playback]\nvolume = 0.25\n";
        let config = Config::from_toml_str(text, Path::new("x.toml")).expect("parse");
        assert_eq!(config.playback.volume, 0.25);
        assert_eq!(config.library, LibraryConfig::default());
        assert_eq!(config.import, ImportConfig::default());
        assert_eq!(config.obs, ObsConfig::default());
        assert!(!config.extensions.metadata_enrichment);
        assert!(!config.extensions.natural_language_search);
    }

    #[test]
    fn volume_is_clamped() {
        let config = Config::from_toml_str("[playback]\nvolume = 7.0\n", Path::new("x.toml"))
            .expect("parse");
        assert_eq!(config.playback.volume, 1.0);
        let config = Config::from_toml_str("[playback]\nvolume = -1.0\n", Path::new("x.toml"))
            .expect("parse");
        assert_eq!(config.playback.volume, 0.0);
    }

    #[test]
    fn nan_volume_falls_back_to_default() {
        let mut config = Config::default();
        config.playback.volume = f32::NAN;
        config.sanitize();
        assert_eq!(config.playback.volume, DEFAULT_VOLUME);
    }

    #[test]
    fn crossfade_is_off_by_default_and_its_length_is_clamped() {
        let old = Config::from_toml_str("[playback]\nvolume = 0.5\n", Path::new("x.toml"))
            .expect("parse");
        assert_eq!(old.playback.active_crossfade_secs(), 0.0);
        assert_eq!(old.playback.crossfade_secs, DEFAULT_CROSSFADE_SECS);
        let text = "[playback]\ncrossfade = true\ncrossfade_secs = 90\n";
        let config = Config::from_toml_str(text, Path::new("x.toml")).expect("parse");
        assert_eq!(config.playback.active_crossfade_secs(), 12.0);
    }

    #[test]
    fn unknown_theme_is_a_parse_error() {
        let result = Config::from_toml_str("[appearance]\ntheme = \"neon\"\n", Path::new("x.toml"));
        assert!(matches!(result, Err(CoreError::ConfigParse { .. })));
    }

    #[test]
    fn import_folder_defaults_inside_music() {
        let default = ImportConfig::default().resolved_folder().expect("folder");
        assert!(default.ends_with(DEFAULT_IMPORT_FOLDER));
        let custom = ImportConfig {
            folder: Some(PathBuf::from("E:/Downloads/Music")),
            ..ImportConfig::default()
        };
        assert_eq!(
            custom.resolved_folder(),
            Some(PathBuf::from("E:/Downloads/Music"))
        );
    }

    #[test]
    fn obs_is_on_by_default_and_sanitized() {
        let config = Config::default();
        assert!(config.obs.enabled);
        assert!(!config.obs.sound_data);
        assert!(!config.obs.network);
        assert_eq!(config.obs.format, crate::now_playing::DEFAULT_FORMAT);
        let default = Path::new("D:/Save Point/obs");
        assert_eq!(config.obs.resolved_folder(default), default);

        let text = "[obs]\nenabled = true\nfolder = \"E:/Stream\"\nformat = \"   \"\nport = 0\n";
        let config = Config::from_toml_str(text, Path::new("x.toml")).expect("parse");
        assert!(config.obs.enabled);
        assert_eq!(config.obs.format, crate::now_playing::DEFAULT_FORMAT);
        assert_eq!(
            config.obs.resolved_folder(default),
            PathBuf::from("E:/Stream")
        );
        assert_eq!(config.obs.port, crate::now_playing::server::DEFAULT_PORT);

        let long = "x".repeat(MAX_OBS_FORMAT_CHARS + 50);
        let text = format!("[obs]\nformat = \"{long}\"\n");
        let config = Config::from_toml_str(&text, Path::new("x.toml")).expect("parse");
        assert_eq!(config.obs.format.chars().count(), MAX_OBS_FORMAT_CHARS);
    }

    #[test]
    fn missing_file_gives_defaults() {
        let dir = temp_dir("missing");
        let config = Config::load(&dir.join("nope.toml")).expect("load");
        assert_eq!(config, Config::default());
    }

    #[test]
    fn save_then_load_round_trips() {
        let dir = temp_dir("roundtrip");
        let path = dir.join("nested").join("config.toml");
        let mut config = Config::default();
        config.library.folders = vec![PathBuf::from("D:/Music"), PathBuf::from("E:/More")];
        config.playback.volume = 0.5;
        config.save(&path).expect("save");
        assert_eq!(Config::load(&path).expect("load"), config);
    }

    #[test]
    fn broken_file_falls_back_and_is_backed_up() {
        let dir = temp_dir("broken");
        let path = dir.join("config.toml");
        std::fs::write(&path, "this is = = not toml").expect("write");
        let outcome = Config::load_or_default(&path);
        assert_eq!(outcome.config, Config::default());
        assert!(matches!(
            outcome.warning,
            Some(CoreError::ConfigParse { .. })
        ));
        assert!(dir.join("config.toml.bak").exists());
        // The original file is left untouched.
        assert_eq!(
            std::fs::read_to_string(&path).expect("read"),
            "this is = = not toml"
        );
    }

    #[test]
    fn collection_views_read_from_the_library_section() {
        let defaults = LibraryConfig::default();
        assert_eq!(defaults.album_view, CollectionView::Grid);
        assert_eq!(defaults.artist_view, CollectionView::List);
        let text = "[library]\nalbum_view = \"list\"\nartist_view = \"grid\"\n";
        let config = Config::from_toml_str(text, Path::new("x.toml")).expect("parse");
        assert_eq!(config.library.album_view, CollectionView::List);
        assert_eq!(config.library.artist_view, CollectionView::Grid);
    }

    #[test]
    fn albumless_songs_setting_reads_from_the_library_section() {
        assert_eq!(LibraryConfig::default().albumless, AlbumlessSongs::Unknown);
        let text = "[library]\nalbumless = \"hidden\"\n";
        let config = Config::from_toml_str(text, Path::new("x.toml")).expect("parse");
        assert_eq!(config.library.albumless, AlbumlessSongs::Hidden);
    }

    #[test]
    fn update_notice_is_on_until_turned_off() {
        let old = Config::from_toml_str("[playback]\nvolume = 0.5\n", Path::new("x.toml"));
        assert!(old.expect("parse").updates.notify);
        let mut config = Config::default();
        config.updates.notify = false;
        let text = config.to_toml_string().expect("serialize");
        let back = Config::from_toml_str(&text, Path::new("x.toml")).expect("parse");
        assert!(!back.updates.notify);
    }

    #[test]
    fn new_installations_start_dark() {
        assert_eq!(Config::default().appearance.theme, ThemeMode::Dark);
    }

    #[test]
    fn old_dark_theme_reads_as_default_and_colors_are_cleaned() {
        let text =
            "[appearance]\ntheme = \"dark\"\naccent = \"F2C14E\"\ncontrols = \"not a color\"\n";
        let config = Config::from_toml_str(text, Path::new("config.toml")).expect("parse");
        assert_eq!(config.appearance.theme, ThemeMode::Default);
        assert_eq!(config.appearance.accent.as_deref(), Some("#f2c14e"));
        assert_eq!(config.appearance.controls, None);
    }

    #[test]
    fn every_theme_round_trips() {
        for theme in [
            ThemeMode::Default,
            ThemeMode::Light,
            ThemeMode::Dark,
            ThemeMode::Black,
        ] {
            let mut config = Config::default();
            config.appearance.theme = theme;
            let text = config.to_toml_string().expect("serialize");
            let back = Config::from_toml_str(&text, Path::new("config.toml")).expect("parse");
            assert_eq!(back.appearance.theme, theme);
        }
    }

    #[test]
    fn language_defaults_to_automatic_and_round_trips() {
        assert_eq!(Config::default().appearance.language, Language::Automatic);
        let text = "[appearance]\nlanguage = \"es\"\n";
        let config = Config::from_toml_str(text, Path::new("config.toml")).expect("parse");
        assert_eq!(config.appearance.language, Language::Spanish);
        let back =
            Config::from_toml_str(&config.to_toml_string().expect("serialize"), Path::new("c"))
                .expect("parse");
        assert_eq!(back.appearance.language, Language::Spanish);
        let mut config = Config::default();
        config.appearance.language = Language::Portuguese;
        let text = config.to_toml_string().expect("serialize");
        assert!(text.contains("language = \"pt-BR\""));
        let back = Config::from_toml_str(&text, Path::new("c")).expect("parse");
        assert_eq!(back.appearance.language, Language::Portuguese);
    }

    #[test]
    fn cover_shape_defaults_to_square_and_parses_round() {
        assert_eq!(Config::default().appearance.cover_shape, CoverShape::Square);
        let text = "[appearance]\ncover_shape = \"round\"\n";
        let config = Config::from_toml_str(text, Path::new("config.toml")).expect("parse");
        assert_eq!(config.appearance.cover_shape, CoverShape::Round);
    }

    #[test]
    fn overlay_defaults_and_round_trips() {
        let default = OverlayConfig::default();
        assert!(!default.visible);
        assert_eq!(default.shortcut, DEFAULT_OVERLAY_SHORTCUT);
        assert_eq!(default.corner, OverlayCorner::BottomRight);
        let mut config = Config::default();
        config.overlay.corner = OverlayCorner::Custom;
        config.overlay.position = Some([-1200, 40]);
        config.overlay.skin = "neon".into();
        let text = config.to_toml_string().expect("serialize");
        assert!(text.contains("corner = \"custom\""));
        let back = Config::from_toml_str(&text, Path::new("c")).expect("parse");
        assert_eq!(back.overlay, config.overlay);
    }

    #[test]
    fn overlay_values_are_sanitized() {
        let mut config = Config::default();
        config.overlay.opacity = 0.0;
        config.overlay.scale = 9.0;
        config.overlay.skin = "../outside".into();
        config.overlay.corner = OverlayCorner::Custom;
        config.overlay.shortcut = "  Ctrl+K ".into();
        config.sanitize();
        assert_eq!(config.overlay.opacity, MIN_OVERLAY_OPACITY);
        assert_eq!(config.overlay.scale, MAX_OVERLAY_SCALE);
        assert_eq!(config.overlay.skin, DEFAULT_OVERLAY_SKIN);
        assert_eq!(config.overlay.corner, OverlayCorner::BottomRight);
        assert_eq!(config.overlay.shortcut, "Ctrl+K");
        config.overlay.opacity = f32::NAN;
        config.overlay.scale = f32::NAN;
        config.sanitize();
        assert_eq!(config.overlay.opacity, 1.0);
        assert_eq!(config.overlay.scale, 1.0);
    }

    #[test]
    fn hex_colors_parse() {
        assert_eq!(parse_hex_color("#ff8000"), Some([255, 128, 0]));
        assert_eq!(parse_hex_color(" abc "), Some([0xaa, 0xbb, 0xcc]));
        assert_eq!(parse_hex_color("#12345"), None);
        assert_eq!(parse_hex_color("#gg0000"), None);
        assert_eq!(format_hex_color([1, 2, 255]), "#0102ff");
    }
}
