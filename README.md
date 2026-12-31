<p align="center">
  <img src="crates/app/assets/logo.svg" width="128" alt="Save Point logo: a floppy disk in front of a vinyl record">
</p>

<h1 align="center">Save Point</h1>

<p align="center">
  <a href="README.md"><img src="docs/buttons/lang-en.svg" height="36" alt="English"></a>
  &nbsp;
  <a href="README.es.md"><img src="docs/buttons/lang-es.svg" height="36" alt="Español"></a>
  &nbsp;
  <a href="README.pt-BR.md"><img src="docs/buttons/lang-pt-br.svg" height="36" alt="Português"></a>
</p>

<p align="center">
  <a href="https://github.com/chaska-dev/Save-Point/releases/latest"><img src="https://img.shields.io/github/v/release/chaska-dev/Save-Point?label=release&color=f2c14e" alt="Latest release"></a>
  <a href="https://github.com/chaska-dev/Save-Point/releases"><img src="https://img.shields.io/github/downloads/chaska-dev/Save-Point/total?color=4a5e9c" alt="Downloads"></a>
  <img src="https://img.shields.io/badge/Windows-10%20%7C%2011-0078D4?logo=windows" alt="Windows 10 and 11">
  <img src="https://img.shields.io/badge/size-~26%20MB-2c3b70" alt="About 26 MB">
  <img src="https://img.shields.io/badge/RAM-%3C60%20MB%20idle-2c3b70" alt="Under 60 MB of RAM while idle">
  <a href="https://slint.dev"><img src="https://img.shields.io/badge/Rust%20%2B%20Slint-native-dea584?logo=rust" alt="Native Rust and Slint"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-3da639" alt="MIT license"></a>
  <a href="https://discord.gg/Vw9HrA229u"><img src="https://img.shields.io/badge/Discord-join-5865F2?logo=discord&logoColor=white" alt="Join the Discord"></a>
</p>

<p align="center"><b>Your local music, like the music room of a game.</b></p>

<p align="center">
  A light, native music player for Windows, with overlays for OBS and your desktop.<br>
  No Electron, no browser inside: it opens almost instantly.
</p>

<p align="center">
  <a href="https://github.com/chaska-dev/Save-Point/releases/latest"><img src="docs/buttons/download.svg" height="56" alt="Download for Windows"></a>
  &nbsp;
  <a href="#obs-overlay"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/buttons/obs-dark.svg"><img src="docs/buttons/obs-light.svg" height="56" alt="See the OBS overlays"></picture></a>
  &nbsp;
  <a href="https://discord.gg/Vw9HrA229u"><img src="docs/buttons/discord.svg" height="56" alt="Join the Discord"></a>
</p>

> [!TIP]
> **Share your overlays on [our Discord](https://discord.gg/Vw9HrA229u).** Made an OBS overlay (an
> `.html` file) or a desktop overlay skin (an `overlay.slint` file)? Post it
> there so anyone can download it and use it in a minute, or grab one someone
> else made. Questions and ideas are welcome too.

<p align="center">
  <a href="#obs-overlay">OBS overlay</a> ·
  <a href="#desktop-overlay">Desktop overlay</a> ·
  <a href="#features">Features</a> ·
  <a href="#install">Install</a> ·
  <a href="#build-from-source">Build</a> ·
  <a href="https://github.com/chaska-dev/Save-Point/releases">Releases</a> ·
  <a href="https://discord.gg/Vw9HrA229u">Discord</a>
</p>

<p align="center">
  <img src="docs/screenshots/home.png" width="880" alt="Save Point home in the dark scheme: the playlist played last, its songs, and the collections shelf">
</p>

## OBS overlay

Show the song you are playing on your stream. Four styles come with the app:

| Music Room (`widget.html`) | Glass (`widget-glass.html`) |
| --- | --- |
| <img src="docs/screenshots/obs-music-room.gif" width="400" alt="Music Room overlay: cover in a gold frame, title and artist on an indigo panel, sliding in"> | <img src="docs/screenshots/obs-glass.gif" width="400" alt="Glass overlay: rounded translucent panel with cover, title, artist, equalizer and progress bar"> |
| **Vinyl (`widget-vinyl.html`)** | **Pixel (`widget-pixel.html`)** |
| <img src="docs/screenshots/obs-vinyl.gif" width="400" alt="Vinyl overlay: a record slides out of the cover and spins next to the title, artist and progress bar"> | <img src="docs/screenshots/obs-pixel.gif" width="400" alt="Pixel overlay: retro pixel frame with cover, title, artist and a block progress bar"> |

**Add it to OBS:**

1. In Save Point, open **Settings > Stream (OBS)**, pick a style and press
   **Copy path**.
2. In OBS, add a **Browser** source, tick **Local file** and paste the path.
3. Set the size to **600 x 200**.

<p align="center">
  <img src="docs/screenshots/obs-settings.en.png" width="880" alt="Stream (OBS) page in Settings: the included styles and your own on the left, a large preview, the path to copy and the options">
</p>

**OBS on another PC?** Turn on **OBS on another PC** in the same page, press
**Copy address** and paste it in the Browser source's **URL**, with **Local
file** unticked. Both PCs must be on the same network.

Otherwise there is no server or port: OBS reads local files from the `obs` folder next to
`savepoint.exe`. It also has `nowplaying.txt` and `cover.png` for plain Text
and Image sources.

### Make your own

Each style is a single HTML file. Copy one in the `obs` folder with a new
name (for example `widget-mine.html`) and change its colors and layout. It
shows up in **Settings > Stream (OBS)** with a picture that Save Point takes
of it (this needs Edge, Chrome or Brave installed). `AGENTS.md`, in the same folder, has the rules, so you can
also ask an AI agent: *"Read AGENTS.md and make widget-mine.html look like
X"*. Share it on [Discord](https://discord.gg/Vw9HrA229u) when it is ready.

**Import**, in the same page, adds styles other people share (`.html` or
`.zip`) without replacing yours, and **Delete** sends the chosen one to the
Recycle Bin.

Here is **Lily**, a personal overlay made that way (not included in the app):

<p align="center">
  <img src="docs/screenshots/obs-lily.gif" width="600" alt="Lily, a custom overlay: a large cover over a parchment frame with white lilies, rusty gears turning, and a vine progress bar ending in a lily">
</p>

## Desktop overlay

A small window that floats above every other app with the song that is
playing. Turn it on in **Settings > Desktop overlay** and toggle it with
`Ctrl` + `Alt` + `O`. Drag it anywhere, set its opacity, or make it
click-through.

| `save-point` | `minimal` |
| --- | --- |
| <img src="docs/screenshots/overlay-save-point.png" width="360" alt="save-point skin: dark blue card with the cover, a yellow NOW PLAYING label, title, artist and a progress bar with times"> | <img src="docs/screenshots/overlay-minimal.png" width="320" alt="minimal skin: dark pill with a round cover and the title and artist on one line"> |

### 3D skins (optional)

Turn on **HTML and 3D skins** in **Settings > Desktop overlay > Configure** to
get three more, modelled in 3D and moving with the music. Free, like the rest:

<p align="center">
  <img src="docs/screenshots/overlay-floppy-3d.webp" width="460" alt="floppy-3d skin, recorded: on every new song the 3D floppy disk comes out of its drive, turns to show the new cover and goes back in"><br>
  <code>floppy-3d</code>: the disk comes out and goes back in with every new song.
</p>

| `vinyl-3d` | `cassette-3d` |
| --- | --- |
| <img src="docs/screenshots/overlay-vinyl-3d.png" width="280" alt="vinyl-3d skin: a 3D record with the cover as its label and a tonearm, next to a dark card with title, artist and progress"> | <img src="docs/screenshots/overlay-cassette-3d.png" width="240" alt="cassette-3d skin: a 3D cassette with the title and artist on its paper label and tape that winds with the song"> |

They are off by default, and then cost nothing. While one is on the desktop
it uses 100 to 150 MB more memory and some of the graphics card. They need
Windows with **WebView2**, a free Microsoft component that Windows 11 and
up-to-date Windows 10 already have; without it the rest of the app works the
same, and Settings has a button to get it. Every skin, yours or
imported, is held to 60 frames a second, however fast the screen is.

You can make these too, with HTML, CSS and Three.js: drop an `.html` file in
the overlays folder (its picture for Settings is taken for you), or copy one of the folders
and edit its `overlay.html`. A skin cannot reach the internet or your other
files. `AGENTS.md` lists the data it gets and all the limits.

### Make your own skin

Open `%APPDATA%\SavePoint\overlays`, copy the `save-point` or `minimal`
folder with a new name, and edit its `overlay.slint`. Then press **Reload**
in **Settings > Desktop overlay > Configure** and pick it. `AGENTS.md` in that folder has the rules, for you
or for an AI agent. If a skin has an error, Settings shows the line and
keeps the default skin meanwhile. Share your skin folder on
[Discord](https://discord.gg/Vw9HrA229u), or find more there.

### Import, delete and share

In **Settings > Desktop overlay > Configure**, **Import** adds skins from a
`.zip`, a `.html` or an `overlay.slint`. To add a whole folder, paste it in with
**Open folder** and press **Reload**. Nothing you already have is replaced. **Delete** sends the chosen
skin to the Recycle Bin; the ones that come with the app cannot be deleted.

## Features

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
    <td width="50%"><img src="docs/screenshots/albums.png" alt="Albums grid with covers, and the switch to a list"></td>
    <td width="50%"><img src="docs/screenshots/settings-obs.en.png" alt="Settings on one board: appearance, library, desktop overlay and OBS, each in its own card"></td>
  </tr>
  <tr>
    <td align="center">Albums</td>
    <td align="center">Settings on one board, light scheme</td>
  </tr>
</table>

- **Your library, always up to date:** pick your music folders and new,
  changed or deleted files show up on their own.
- **Formats:** MP3, FLAC, OGG Vorbis, Opus, WAV, AAC / M4A and ALAC.
- **Songs, albums, artists, favorites and playlists**, with instant search.
  See albums and artists as a grid or a list, with square or round covers.
- **Playlists** with your own order (drag songs) and custom covers.
- **Crossfade** between songs, from 1 to 12 seconds (off by default). Albums
  played in order keep their own transitions.
- **Rename songs, albums and playlists**; song and album names are saved
  into the files' tags.
- **YouTube playlists to local files** (optional, see
  [below](#import-youtube-playlists)).
- **Mini player:** shrink the window and it becomes a compact player.
- **Media keys** and the Windows media controls.
- **Looks:** Dark, Indigo, Light and Black schemes, your own accent color.
- **Languages:** English, Spanish and Brazilian Portuguese.
- **Picks up where you left off:** queue, song, position and volume.

<p align="center">
  <img src="docs/screenshots/mini.png" width="240" alt="Mini player: cover, song, progress and controls in a small window">
</p>

**Shortcuts:** `Space` play / pause · `Ctrl` + `→` / `←` next / previous ·
`Esc` close the open view.

## Install

1. Download the installer from the
   [**latest release**](https://github.com/chaska-dev/Save-Point/releases/latest):
   `SavePoint-<version>-obs-setup.exe` (with the OBS overlay) or
   `SavePoint-<version>-setup.exe` (the player alone). Install only one.
2. Run it. It installs for your user only, with no administrator rights.

Requires 64-bit Windows 10 or 11. To update, press **Check for updates** in
**Settings**; your library and settings are kept. Save Point tells you when
there is a new version; you can turn that notice off for good. To uninstall,
use **Settings > Apps** in Windows.

> **"Windows protected your PC"?** The installer is not signed yet: click
> **More info**, then **Run anyway**. Some antivirus programs flag new
> unsigned apps by mistake (for example `Wacatac.B!ml`). You can also
> [build it yourself](#build-from-source).

## Import YouTube playlists

The **Import** section turns a YouTube or YouTube Music playlist into local
songs, with the best audio, clean tags and a cover, skipping songs you
already have. It uses `yt-dlp`, `ffmpeg` and `Deno` (the JavaScript runtime
`yt-dlp` needs for YouTube), which the installer sets up. If they are
missing, install them in PowerShell:

```powershell
winget install yt-dlp.yt-dlp
```

```powershell
winget install Gyan.FFmpeg
```

```powershell
winget install DenoLand.Deno
```

YouTube changes its protection every few weeks, and an old `yt-dlp` then
fails every download with `HTTP Error 403: Forbidden`. The Import section
then offers **Repair now**, which updates `yt-dlp` and installs `Deno`.

The app never streams: everything it plays is a file on your PC. Only
import content you have the right to download.

## Where your data lives

| What | Where |
| --- | --- |
| Settings (`config.toml`) and desktop overlay skins | `%APPDATA%\SavePoint` |
| Library, playlists, session and log | `%LOCALAPPDATA%\SavePoint` |
| Imported songs | `Music\Imports` (can be changed) |

The app never changes your music files, except the tags you rename and the
songs it imported.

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

For the installer, install [cargo-packager](https://github.com/crabnebula-dev/cargo-packager)
once (`cargo install cargo-packager --locked`), then run
`cargo packager --release` inside `crates\app`. Tests:
`cargo test --workspace`.

| Folder | Contents |
| --- | --- |
| `crates/core` | Logic without UI: audio, library (SQLite), queue, importer, settings. |
| `crates/app` | The app: Slint UI, translations, icon and installer settings. |

**Branches:** `main` is the player with the OBS overlay; `without-obs` is the
player alone.

## Credits and license

Made with ❤️ by [chaska](https://github.com/chaska-dev). Built with
[Slint](https://slint.dev) (royalty-free license) and
[Symphonia](https://github.com/pdeljanov/Symphonia) for audio.
[MIT](LICENSE) licensed.
