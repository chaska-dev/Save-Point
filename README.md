<p align="center">
  <img src="crates/app/assets/logo.svg" width="128" alt="Save Point logo: a floppy disk in front of a vinyl record">
</p>

<h1 align="center">Save Point</h1>

<p align="center">Your local music, like the music room of a game.</p>

Save Point is a lightweight, native music player for Windows. It is written
in Rust with a [Slint] interface: no Electron, no embedded browser. It opens
almost instantly, the program is about 16 MB, and it stays under 60 MB of
RAM while idle, even with libraries of thousands of songs.

Besides your own music, it can import YouTube / YouTube Music playlists as
local files, with the best available audio, clean tags and a cover.

**This is the `main-obs` branch:** the player plus a "Now playing" overlay
for OBS that shows the song that is playing on your stream (see
[OBS overlay](#obs-overlay)).

[Slint]: https://slint.dev

<p align="center">
  <img src="docs/screenshots/home.png" width="880" alt="Save Point home in the dark scheme: the playlist played last, its songs, and the collections shelf">
</p>

<table>
  <tr>
    <td width="50%"><img src="docs/screenshots/now-playing.png" alt="Expanded now playing view with a large cover and the queue"></td>
    <td width="50%"><img src="docs/screenshots/playlist.png" alt="Playlist page with its songs and the sort menu"></td>
  </tr>
  <tr>
    <td align="center">Now playing, with the queue</td>
    <td align="center">Playlist page, with its sort menu</td>
  </tr>
  <tr>
    <td width="50%"><img src="docs/screenshots/albums.png" alt="Albums grid with covers"></td>
    <td width="50%"><img src="docs/screenshots/settings-light.png" alt="Settings in the light scheme: language, color scheme, accent and controls colors"></td>
  </tr>
  <tr>
    <td align="center">Albums</td>
    <td align="center">Settings, light scheme</td>
  </tr>
</table>

<p align="center">
  <img src="docs/screenshots/mini.png" width="240" alt="Mini player: cover, song, progress and controls in a small window"><br>
  Shrink the window and it turns into a pocket-sized mini player.
</p>

## Install

1. Open the [**latest release**](../../releases/latest).
2. Download `SavePoint-<version>-obs-setup.exe` (with the OBS overlay) or
   `SavePoint-<version>-setup.exe` (the player only). Install just one: both
   use the same installation and the last one replaces the other.
3. Run it and follow the steps. It installs for your user only, so it does
   not ask for administrator rights. It also installs the two free programs
   the YouTube import needs (`yt-dlp` and `ffmpeg`) with `winget`, which can
   take a few minutes.

> **Windows SmartScreen or antivirus warnings.** The installer is not code
> signed yet, so Windows may show "Windows protected your PC" the first time:
> click **More info**, then **Run anyway**. Some antivirus engines flag new,
> unsigned programs by heuristics (for example `Wacatac.B!ml`); this is a
> false positive. You can always build the app yourself from this source
> code (see [Build from source](#build-from-source)).

To update from version 0.2.3 on, open **Settings > About** and press
**Check for updates**: if there is a newer version, **Update** downloads
its installer from this repository's Releases, closes the app, installs
over it and opens it again. Nothing is sent until you press the button.
You can also run the installer of a newer version over the old one. Either
way your library, favorites, playlists and settings are kept.

To uninstall, use **Settings > Apps** in Windows. The uninstaller asks
whether to delete your data as well.

**Requirements:** 64-bit Windows 10 or 11.

## Features

- **Your local library.** Pick your music folders in Settings; they are
  scanned and watched, so new, changed and deleted files show up on their
  own.
- **Formats:** MP3, FLAC, OGG Vorbis, Opus, WAV, AAC / M4A and ALAC.
- **Sections:** Home, Songs, Albums, Artists, Favorites, Playlists, Queue,
  Import and Settings, with album, artist and playlist pages and instant
  search.
- **Expanded "Now playing" view** with a large cover and the queue.
- **Sorting:** the Songs view and playlist pages sort by title, artist,
  album, date added or length, or keep your own order: drag songs to
  arrange them (a playlist keeps the new order).
- **Your own playlists:** make one from the Playlists view, or add any
  song with its **+** button (the queue button next to it adds it to the
  queue). A short notice confirms where it went.
- **Rename songs, albums and playlists** with the pencil button. Song and
  album names are written into the music files' tags, so other players see
  them too; the song that is playing gets its file updated once it stops.
- **Playlists with custom covers.**
- **Media keys** and the Windows media overlay (play, pause, next,
  previous).
- **Mini player:** make the window small (down to 300 x 240) and it becomes
  a compact player with the cover, the song, progress and controls.
- **Desktop overlay:** a small window above every other app with the song
  that is playing, in a corner or wherever you drag it, with its own
  opacity, click-through and a global shortcut (`Ctrl` + `Alt` + `O` by
  default). Its look is a skin you can swap or make yourself (see below).
- **English and Spanish:** pick the language in Settings, or let it follow
  Windows.
- **Appearance:** four color schemes (Dark by default, Indigo, Light and Black), an
  accent color and a controls color of your choice (from a palette or as a
  `#rrggbb` code), and a custom title bar in the theme's colors.
- The session (queue, song, position and volume) is saved and restored the
  next time you open the app.

### Keyboard shortcuts

| Key | Action |
| --- | --- |
| `Space` | Play / pause |
| `Ctrl` + `→` | Next song |
| `Ctrl` + `←` | Previous song |
| `Esc` | Close the expanded view or the open page |
| Double click on the title bar | Maximize / restore |

## OBS overlay

While it is on (the default, under **Settings > Stream (OBS)**), the app
writes the current song to the `obs` folder next to `savepoint.exe`:

| File | Purpose |
| --- | --- |
| `widget.html` | "Music Room" overlay, in the app's colors. |
| `widget-glass.html`, `widget-vinyl.html`, `widget-pixel.html` | Three more styles: glass, vinyl and pixel. |
| `nowplaying.txt`, `title.txt`, `artist.txt`, `album.txt` | Plain text for OBS Text sources. |
| `cover.png` | The song's cover. |
| `nowplaying.json` | The data the overlays read. |
| `AGENTS.md` | A guide to designing your own overlay. |

The four bundled styles (Settings shows the same previews while the
overlay is on):

| `widget.html` (Music Room) | `widget-glass.html` (Glass) |
| --- | --- |
| <img src="docs/screenshots/obs-music-room.png" width="400" alt="Music Room overlay: cover in a gold frame, title and artist on an indigo panel"> | <img src="docs/screenshots/obs-glass.png" width="400" alt="Glass overlay: rounded translucent panel with cover, title, artist and progress bar"> |
| **`widget-vinyl.html` (Vinyl)** | **`widget-pixel.html` (Pixel)** |
| <img src="docs/screenshots/obs-vinyl.png" width="400" alt="Vinyl overlay: cover sliding out of a record, with title, artist and progress bar"> | <img src="docs/screenshots/obs-pixel.png" width="400" alt="Pixel overlay: retro pixel frame with cover, title, artist and a block progress bar"> |

To add it to OBS:

1. In the app's Settings, press **Copy path** in the Stream (OBS) section.
2. In OBS, add a **Browser** source, tick **Local file** and paste the path.
   For another style, change the file name to `widget-glass.html`,
   `widget-vinyl.html` or `widget-pixel.html`.
3. Source size: **600 x 200**.

The progress bar moves on its own and catches up after you seek. You can
hide the overlay while paused and change the text format (for example
`{title} — {artist}`). **Restore widgets** puts back the bundled styles and
loses edits made to them; a file with another name, such as
`widget-mine.html`, is never touched.

No server or port is needed: OBS reads local files, and the app only
writes them when the song, the play state or the position changes.

## Desktop overlay skins

Turn the overlay on in **Settings > Desktop overlay**. Each look is a skin:
a folder in `%APPDATA%\SavePoint\overlays` with an `overlay.slint` file,
written in the [Slint](https://slint.dev) language and loaded while the app
runs. Two come with the app, `save-point` and `minimal`.

To make your own, copy one of them to a new folder, change it and press
**Reload** in Settings. The `AGENTS.md` file in that folder lists the data
a skin gets (title, artist, album, cover, progress and times) and the
rules, so you can also ask an AI agent to "make the overlay look like X".
If a skin has an error, Settings shows the file, the line and the problem,
and the overlay keeps the default skin meanwhile.

## Importing YouTube playlists (optional)

The **Import** section turns a YouTube or YouTube Music playlist into local
songs: it keeps the best available audio without re-encoding it, cleans up
titles and tags, adds a square cover, keeps the original order and skips
songs you already have.

This uses two free external programs, `yt-dlp` and `ffmpeg`. The installer
sets them up for you with `winget`; versions you already have are left
alone. If that step failed (for example without internet while
installing), the Import section says what is missing, and you can install
them from a terminal (PowerShell):

```powershell
winget install yt-dlp.yt-dlp
```

```powershell
winget install Gyan.FFmpeg
```

The app finds them on its own. If they live in an unusual folder, set their
paths in `config.toml` (`ytdlp_path` and `ffmpeg_path`, in the `[import]`
section). They only run while you import. The app never streams anything:
everything it plays is a file on your PC.

Only import content you have the right to download.

## Where your data lives

| What | Where |
| --- | --- |
| Settings (`config.toml`) | `%APPDATA%\SavePoint` |
| Desktop overlay skins | `%APPDATA%\SavePoint\overlays` |
| Library, favorites, playlists, session and log | `%LOCALAPPDATA%\SavePoint` |
| Imported songs | `Music\Imports` (can be changed in the Import section) |

If you used an earlier version called "Music Player", the app moves your
data from the old `MusicPlayer` folders the first time it starts.

The app never modifies your music files, except to clean the tags of songs
it imported itself.

## Build from source

You need [Rust](https://rustup.rs) 1.96 or newer.

```powershell
git clone https://github.com/chaska-dev/Save-Point.git
```

```powershell
cd Save-Point
```

```powershell
cargo run --release -p music-app
```

To build the installer, install [cargo-packager] once, then run it from the
app crate. The installer lands in `target\release\` and, on this branch,
includes the `obs` folder with the overlays.

```powershell
cargo install cargo-packager --locked
```

```powershell
cd crates\app
```

```powershell
cargo packager --release
```

Run the tests with `cargo test --workspace`.

[cargo-packager]: https://github.com/crabnebula-dev/cargo-packager

### Project layout

| Folder | Contents |
| --- | --- |
| `crates/core` | Logic without UI: audio, library (SQLite), queue, importer, settings. |
| `crates/app` | The app: Slint UI (`ui/`), bridges to the core (`src/`), translations (`lang/`), icon and installer settings. |
| `docs/screenshots` | The pictures in this README. |
| `crates/app/ui/theme.slint` | Every color, size and timing of the interface. |

## Branches

- `main`: the player.
- `main-obs` (this branch): the player plus the "Now playing" overlay for
  OBS.

## Credits

Made with ❤️ by [chaska](https://github.com/chaska-dev).

The logo is `crates/app/assets/logo.svg`; the PNG and ICO icons are
exported from it. The interface is built with [Slint](https://slint.dev) under its royalty-free
license (which is why Settings shows the "Made with Slint" badge). Audio
decoding by [Symphonia](https://github.com/pdeljanov/Symphonia).

## License

[MIT](LICENSE): you may use, copy, modify and distribute the code freely, as
long as the copyright notice is kept.
