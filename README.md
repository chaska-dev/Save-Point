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

<p align="center">Your local music, like the music room of a game.</p>

<p align="center">
  <a href="https://discord.gg/Vw9HrA229u"><img src="docs/buttons/discord.svg" height="56" alt="Join the Discord"></a>
</p>

> [!TIP]
> **Share your overlays on [our Discord](https://discord.gg/Vw9HrA229u).** Made a desktop overlay
> skin (an `overlay.slint` file) or an OBS overlay (an `.html` file)? Post it
> there so anyone can download it and use it in a minute, or grab one someone
> else made. Questions and ideas are welcome too.

Save Point is a lightweight, native music player for Windows. It is written
in Rust with a [Slint] interface: no Electron, no embedded browser. It opens
almost instantly, the program is about 25 MB, and it stays under 60 MB of
RAM while idle, even with libraries of thousands of songs.

Besides your own music, it can import YouTube / YouTube Music playlists as
local files, with the best available audio, clean tags and a cover.

**This is the `without-obs` branch:** the player alone. The `main` branch
has the same player plus a "Now playing" overlay for OBS.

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
    <td width="50%"><img src="docs/screenshots/albums.png" alt="Albums grid with covers, and the switch to a list"></td>
    <td width="50%"><img src="docs/screenshots/settings.en.png" alt="Settings on one board: appearance, library, desktop overlay and about, each in its own card"></td>
  </tr>
  <tr>
    <td align="center">Albums</td>
    <td align="center">Settings on one board, light scheme</td>
  </tr>
</table>

<p align="center">
  <img src="docs/screenshots/mini.png" width="240" alt="Mini player: cover, song, progress and controls in a small window"><br>
  Shrink the window and it turns into a pocket-sized mini player.
</p>

## Install

1. Open the [**latest release**](../../releases/latest).
2. Download `SavePoint-<version>-setup.exe`.
3. Run it and follow the steps. It installs for your user only, so it does
   not ask for administrator rights. It also installs the free programs
   the YouTube import needs (`yt-dlp`, `ffmpeg` and `Deno`) with `winget`,
   which can take a few minutes.

> **Windows SmartScreen or antivirus warnings.** The installer is not code
> signed yet, so Windows may show "Windows protected your PC" the first time:
> click **More info**, then **Run anyway**. Some antivirus engines flag new,
> unsigned programs by heuristics (for example `Wacatac.B!ml`); this is a
> false positive. You can always build the app yourself from this source
> code (see [Build from source](#build-from-source)).

To update from version 0.2.3 on, open **Settings > About** and press **Check
for updates**: if there is a newer version, **Update** downloads its installer
from this repository's Releases, closes the app, installs over it and opens it
again. Save Point also looks for a new version when it opens and tells you in a
small window; **Don't show again** there, or the switch in **About**, turns
that off for good, and then it only asks GitHub when you press the button.
Updating leaves your shortcuts as they are. You can also run the installer of a
newer version over the old one. Either way your library, favorites, playlists
and settings are kept.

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
- **Grid or list:** see albums and artists as covers or as a list, with square
  or round covers.
- **Expanded "Now playing" view** with a large cover and the queue.
- **Sorting:** the Songs view and playlist pages sort by title, artist,
  album, date added or length, or keep your own order: drag songs to
  arrange them (a playlist keeps the new order).
- **Crossfade:** the end of a song can blend into the start of the next one.
  Turn it on in Settings and choose how long, from 1 to 12 seconds. Songs that
  follow each other on the same album keep playing without a fade.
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
- **English, Spanish and Brazilian Portuguese:** pick the language in Settings, or let it follow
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

## Desktop overlay

A small window that stays above every other app (a game, a video, your
browser) and shows the song that is playing. Turn it on in **Settings >
Desktop overlay**, then show or hide it with `Ctrl` + `Alt` + `O`. Drag it
anywhere or snap it to a corner, set its opacity, and make it click-through
so it never gets in the way.

Its look is a **skin**. Two come with the app:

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

Anyone can make one. There is nothing to install or compile:

1. Open `%APPDATA%\SavePoint\overlays` (paste it in the File Explorer
   address bar).
2. Copy the `save-point` or `minimal` folder and give the copy a new name,
   for example `neon`.
3. Edit `neon\overlay.slint`, a short text file in the
   [Slint](https://slint.dev) language: colors, sizes, fonts and layout.
4. In **Settings > Desktop overlay**, press **Configure**, then **Reload**, and
   pick `neon`.

The `AGENTS.md` file in that folder has the rules and the data a skin gets
(title, artist, album, cover, progress and times). You can also give it to
an AI agent and ask: "Read AGENTS.md and make a skin that looks like X".
If a skin has an error, Settings shows the file, the line and the problem,
and the overlay keeps the default skin meanwhile. To get a bundled skin
back after editing it, delete its folder and restart Save Point.

### Import, delete and share

In **Settings > Desktop overlay > Configure**, **Import** adds skins from a
`.zip`, a `.html` or an `overlay.slint`. To add a whole folder, paste it in with
**Open folder** and press **Reload**. Nothing you already have is replaced. **Delete** sends the chosen
skin to the Recycle Bin; the ones that come with the app cannot be deleted.

Made one you like? Share its folder as a `.zip` on [Discord](https://discord.gg/Vw9HrA229u), or find more
there.

## Importing YouTube playlists (optional)

The **Import** section turns a YouTube or YouTube Music playlist into local
songs: it keeps the best available audio without re-encoding it, cleans up
titles and tags, adds a square cover, keeps the original order and skips
songs you already have.

This uses three free external programs: `yt-dlp`, `ffmpeg` and `Deno`
(the JavaScript runtime recent `yt-dlp` versions need to read YouTube). The
installer sets them up for you with `winget` and updates a `yt-dlp` you
already have. If that step failed (for example without internet while
installing), the Import section says what is missing, and you can install
them from a terminal (PowerShell):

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
fails every download with `HTTP Error 403: Forbidden`. When that happens,
the Import section offers **Repair now**, which updates `yt-dlp` and
installs `Deno` if it is missing.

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
app crate. The installer lands in `target\release\`.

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

- `main`: the player plus a "Now playing" overlay for OBS (shows the
  song that is playing on a stream).
- `without-obs` (this branch): the player alone, without the OBS overlay.

## Credits

Made with ❤️ by [chaska](https://github.com/chaska-dev).

The logo is `crates/app/assets/logo.svg`; the PNG and ICO icons are
exported from it. The interface is built with [Slint](https://slint.dev) under its royalty-free
license (which is why Settings shows the "Made with Slint" badge). Audio
decoding by [Symphonia](https://github.com/pdeljanov/Symphonia).

## License

[MIT](LICENSE): you may use, copy, modify and distribute the code freely, as
long as the copyright notice is kept.
