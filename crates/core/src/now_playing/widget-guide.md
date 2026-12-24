# Rules for restyling the OBS "now playing" overlay

This folder belongs to **Save Point**. The player writes the song that is
playing here, and the `widget*.html` files show it on stream through an OBS
**Browser source** with **Local file** checked.

Read this file before you change any overlay, whether you are a person or
an AI agent asked to "make the widget look like X". The design is yours to
change. The data contract and the script are not.

> The player rewrites this file at start-up so it always matches the files
> it writes. Keep your notes somewhere else.

## Files in this folder

| File | Who writes it | What it is |
| --- | --- | --- |
| `widget.html` | Player, once | Music Room style, in the player's own colors. |
| `widget-glass.html` | Player, once | Glass style: frosted card tinted by the cover, equalizer (it follows the real sound when sound data is on), elapsed and remaining time. |
| `widget-vinyl.html` | Player, once | Vinyl style: sleeve with a spinning record, dark card with an accent edge. |
| `widget-pixel.html` | Player, once | Pixel style: retro game frame, scanlines, pixel lettering, segmented bar. |
| `nowplaying.json` | Player, on every change | The data every overlay reads. |
| `cover.png` | Player, on every song | The album cover, or a 1 x 1 transparent pixel when there is none. |
| `sound.json` | Player, 24 times a second while a song plays | Sound statistics, only when **Sound data for overlays** is on (see "Sound statistics"). |
| `nowplaying.txt`, `title.txt`, `artist.txt`, `album.txt` | Player, on every song | Plain text for OBS Text sources. |
| `AGENTS.md` | Player, at start-up | This file. |

"Once" means the player writes the file only when it is missing, or when
the user presses **Restore widgets** in Settings. Restore puts back all four
bundled overlays and loses edits made to them. A file with another name, for
example `widget-mine.html`, is never touched.

## How to make a new design

1. Copy the bundled overlay that is closest to what you want, under a new
   name such as `widget-mine.html`. Do not edit a bundled file in place: a
   restore would erase the work.
2. Change the markup inside `<div id="box">` and everything in `<style>`.
3. Keep the `<script>` block exactly as it is (see "The script" below).
4. Test it: in OBS, point the Browser source at the new file and play a
   song in the player. Then try a song with a very long title, a song with
   no cover and a pause.
5. Keep the page at 600 x 200 (see "Size and layout").

## Sharing a design

Share the `.html` file, or a `.zip` with it and its pictures when they are
separate files. Whoever gets it opens **Settings > Stream (OBS)** and presses
**Import**. Nothing is replaced: a design whose name is taken gets a number,
and a `.zip` with a picture whose name is used by a different file is refused,
so give pictures names of their own. **Delete** sends only the `.html` file to
the Recycle Bin, since designs may share pictures.

## The data: `nowplaying.json`

The script reads this file once a second. It is replaced atomically, so it
is never half written. Example:

```json
{"visible":true,"title":"Neon Rain Drive","artist":"The Paper Satellites",
 "album":"Night Lines","line":"Neon Rain Drive — The Paper Satellites",
 "cover":true,"playing":true,"position_ms":34000,"duration_ms":187000,
 "at_ms":1765584000000,"sound":false,"stamp":1765584000123}
```

| Field | Type | Meaning |
| --- | --- | --- |
| `visible` | bool | `false` when nothing plays, or when the user hides the overlay while paused. Then hide the box. |
| `title` | string | Song title. Never empty while `visible`. |
| `artist` | string | Artist, or `""` when unknown. |
| `album` | string | Album, or `""` when unknown. |
| `line` | string | Title and artist in the user's own format (Settings > OBS). |
| `cover` | bool | `true` when `cover.png` holds a real cover. |
| `playing` | bool | `true` while the song plays, `false` while paused. |
| `position_ms` | number | Position when the file was written. |
| `duration_ms` | number or null | Song length, or `null` when unknown. Then hide the progress bar. |
| `at_ms` | number | Wall clock (ms since 1970) when `position_ms` was taken. Position now = `position_ms + (Date.now() - at_ms)` while `playing`. |
| `sound` | bool | `true` when the player keeps `sound.json` up to date while a song plays (see "Sound statistics"). |
| `stamp` | number | Grows on every write. Same stamp means nothing changed. |

The player writes the file when the song, the play state or the settings
change, and after a seek. It does not write it every second: the script
moves the progress bar on its own.

Load `cover.png` as `cover.png?v=<stamp>` so the browser does not show a
cached old cover. The script already does this.

## The script

Every overlay ends with the same `<script>` block, marked `Widget core`.
Copy it unchanged. It already does the fetching, the timing and the
animation triggers. A design only needs to give the right elements the
right ids and classes, then style them.

### Hooks the script fills

| Hook | What the script does |
| --- | --- |
| `#box` | Required. The root of the overlay. The script toggles classes on it (below) and sets `--progress` on it. |
| `#cover` | The cover. If it is a `<canvas>`, the script draws the cover into it at the canvas's own `width` and `height` (small sizes plus `image-rendering: pixelated` give a pixel-art look). Otherwise the script sets it as `background-image`. Gets class `empty` when there is no cover. |
| `.cover-art` | Any extra element that should also show the cover, for example a record label. Same rules as `#cover`. |
| `#title`, `#artist`, `#album`, `#line` | Filled with the field of the same name. Each gets class `empty` when its text is blank. |
| `.marquee` on a text hook | When the text is wider than the element, the script adds a second copy and the class `scrolling`, so the text loops across. |
| `#elapsed` | Elapsed time, `m:ss` (or `h:mm:ss`). |
| `#remaining` | Time left, `-m:ss`. |
| `#duration` | Song length, `m:ss`. |

Every hook is optional except `#box`. Leave one out and the script skips it.

### Classes on `#box`

| Class | When |
| --- | --- |
| `shown` | A song is on screen. Without it the box must be invisible (for example `opacity: 0`). Never use `display: none` on `#box`: the script measures text inside it. |
| `changed` | Re-added on every new song. Hang entrance animations on `.box.changed ...`. |
| `playing` / `paused` | Play state. Use them to run or freeze animations (spinning record, equalizer). |
| `has-cover` / `no-cover` | Whether the song has a cover. |
| `has-time` / `no-time` | Whether the length is known. Hide the progress bar with `.no-time`. |

### CSS variables

The script sets these, and the styles read them:

| Variable | Set on | Meaning |
| --- | --- | --- |
| `--progress` | `#box` | 0 to 1. Use it as `transform: scaleX(var(--progress))` or in a `clip-path`. It changes four times a second. |
| `--accent`, `--accent-2`, `--base` | `:root` | Two vivid colors and a dark base taken from the cover. When the cover is grey, missing or unreadable, the script removes them and the values in `:root` apply. |
| `--marquee-shift`, `--marquee-time` | each `.marquee` | Distance and duration of one scroll lap. |

The design sets these in `:root`, and the script reads them once at load:

| Variable | Default | Meaning |
| --- | --- | --- |
| `--poll-ms` | `1000` | How often to read `nowplaying.json`, in ms. Do not go below 250. |
| `--swap-ms` | `220` | Wait between hiding the old song and showing the new one. Match it to the exit transition of `.box`. |
| `--marquee-speed` | `40` | Scroll speed in pixels per second. |
| `--marquee-gap` | `48px` | Space between the two copies of a scrolling text. Used by the styles. |
| `--dynamic-color` | `on` | `off` keeps the colors in `:root` and ignores the cover. |

To fade colors when the song changes, register them with `@property`
(syntax `<color>`) and put a `transition` on `:root`, as the bundled styles
do.

### Marquee styles

Text with class `marquee` needs these rules to scroll. The bundled overlays
have them; keep them in yours:

```css
.marquee { display: block; overflow: hidden; white-space: nowrap; }
.marquee .track { display: inline-flex; gap: var(--marquee-gap); }
.marquee.scrolling .track { animation: marquee var(--marquee-time) linear infinite; }
@keyframes marquee {
  0%, 20% { transform: translateX(0); }
  100% { transform: translateX(var(--marquee-shift)); }
}
```

The 20 % hold is the pause at the start of each lap. The script assumes it,
so keep it at 20 %.

### Your own effects

The script fires a `nowplaying` event on `document` each time the data
changes, with `detail.state` (the JSON) and `detail.songChanged`. Put extra
code in a separate `<script>` after the core one:

```html
<script>
  document.addEventListener("nowplaying", (event) => {
    if (event.detail.songChanged) { /* confetti, sounds, ... */ }
  });
</script>
```

## Sound statistics (optional)

An overlay can react to the music itself: equalizer bars, a cover that
pulses on the kick drum, a glow that grows with the volume. These are
**statistics, not a ready-made visualizer**: plain numbers from 0 to 1 that
the styles turn into whatever the user asked for. `widget-glass.html` uses
them for its equalizer.

They are **off unless both sides ask**:

1. **The player.** The user turns on **Settings > Stream (OBS) > Sound
   data for overlays** (off by default). Then, while a song plays, the
   player measures the sound and rewrites `sound.json` 24 times a second.
   When the song pauses or stops it writes silence once (`playing:
   false`, every value 0) and stops writing. `nowplaying.json` says whether
   the setting is on, in its `sound` field.
2. **The overlay.** It sets `--sound: on` in `:root` and has the
   `Sound core` script (below). Without both, the page never reads
   `sound.json`.

So an overlay that does not use them costs nothing, and one that does only
reads the file while a song plays with the setting on. Only add them when
the user wants the overlay to react to the sound.

### The file: `sound.json`

Replaced atomically like the other files. Example:

```json
{"playing":true,"level":0.612,"bass":0.734,"mid":0.402,"treble":0.201,
 "beat":0.000,"bands":[0.812,0.655,0.431,0.402,0.377,0.240,0.150,0.066],
 "at_ms":1765584000040}
```

| Field | Type | Meaning |
| --- | --- | --- |
| `playing` | bool | `true` while a song plays. `false` in the last write after a pause or stop, with every value at 0. |
| `level` | number | Overall loudness, 0 to 1. |
| `bass` | number | Low frequencies (about 40 to 250 Hz), 0 to 1. |
| `mid` | number | Middle frequencies (about 250 Hz to 4 kHz), 0 to 1. |
| `treble` | number | High frequencies (about 4 to 16 kHz), 0 to 1. |
| `beat` | number | Jumps to 1 on a bass hit (a kick drum), then fades to 0 in about a quarter of a second. |
| `bands` | array of 8 numbers | Eight bands from bass to treble: about 60, 150, 400, 1000, 2400, 5000, 9000 and 14000 Hz, each 0 to 1. |
| `at_ms` | number | Wall clock (ms since 1970) of the write. Much older than `Date.now()` means the player stopped writing (closed or crashed): treat the values as 0. |

These are the same numbers the desktop overlay skins get.

### The `Sound core` script

`widget-glass.html` has a second script block, marked `Sound core`, right
after the `Widget core`. Copy it unchanged, after the `Widget core`, into an
overlay that reacts to the sound, and set the settings below in `:root`.
It reads `sound.json` only while `nowplaying.json` says a song plays with
`sound` on, and stops by itself on pause.

| Variable in `:root` | Default | Meaning |
| --- | --- | --- |
| `--sound` | `off` | `on` turns the script on. Anything else and it does nothing. |
| `--sound-fps` | `24` | Reads a second, 1 to 30. The player writes 24 a second, so more gains nothing. Lower is lighter (12 is enough for slow effects). |

What the script sets on `#box`:

| Hook | Meaning |
| --- | --- |
| `--level`, `--bass`, `--mid`, `--treble`, `--beat` | The fields of the same name, 0 to 1. |
| `--band-0` ... `--band-7` | The eight `bands`, bass (`--band-0`) to treble (`--band-7`), 0 to 1. |
| class `sound` | Live values are arriving. Without it every variable is 0: paused, stopped, setting off or player closed. |

Use `.box.sound` to switch from a resting look (or a fake CSS animation) to
the real values, as `widget-glass.html` does:

```css
.eq i { transform-origin: bottom; transform: scaleY(.25); }
.box.playing .eq i { animation: eq 900ms ease-in-out infinite alternate; }
.box.sound .eq i { animation: none; transition: transform 60ms linear; }
.box.sound .eq i:nth-child(1) { transform: scaleY(max(.15, var(--band-0), var(--band-1))); }
```

Each change also fires a `sound` event on `document`, with `detail.level`,
`detail.bass`, `detail.mid`, `detail.treble`, `detail.beat`, `detail.bands`
(eight numbers) and `detail.live`, for effects of your own in a separate
`<script>` (the rules on `requestAnimationFrame` still apply).

How to read them:

- Values are already smoothed: they rise fast and fall gently. Use them as
  they are. A `transition` longer than one update (about 40 ms) only adds
  delay.
- They are real measurements, measured before the user's volume. Most music
  is louder in the low bands than in the high ones, so `--bass` is usually
  higher than `--treble`. Show it as it is, or scale a band (`calc(var(--band-7)
  * 1.6)`, clamped to 1) only if the user wants even bars.
- Use as many bands as the design needs: four bars can each take two bands
  (`max(var(--band-0), var(--band-1))`), one glow can take just `--bass`.
- Animate only `transform`, `opacity` and `clip-path` with them, as rule 7
  says. They change up to 24 times a second.

Cost: with the setting on, the player measures the sound (eight filters in
the audio thread, no FFT) and writes about 200 bytes 24 times a second, only
while a song plays. The overlay reads one small file 24 times a second.
With the setting off, or paused, neither side does any of it.

## Rules

1. **Keep the background transparent.** `html` and `body` keep
   `background: transparent`. OBS composites the page over the stream.
2. **No network.** No web fonts, CDNs, images or scripts from the
   internet. The stream must work offline, and OBS may block remote loads
   from a local file. Use fonts installed on Windows, or say that the user
   must install one (as the Pixel style does). List a fallback chain that
   ends in a generic family.
3. **Everything in one file.** No separate `.css` or `.js` files. Images
   other than `cover.png` go inline as `data:` URLs or as CSS and SVG.
4. **Do not change the player's files.** Never write, rename or delete
   `nowplaying.json`, `sound.json`, `cover.png` or the `.txt` files. The overlay reads
   them; only the player writes them.
5. **Keep the script.** Do not edit the `Widget core` block, or the
   `Sound core` block when the overlay has it. Change only markup and
   styles, or add a separate script that listens to the `nowplaying` or
   `sound` event.
6. **Plan for real data.** Titles can be 100 characters long and in any
   script (Japanese, Arabic, emoji). Artist and album can be empty. Covers
   can be missing, square or not. Length can be unknown. The layout must
   hold in every case: use `.marquee` or ellipsis for long text, and never
   let text push the box wider.
7. **Stay light.** OBS renders the page all stream long. Animate only
   `transform`, `opacity`, `clip-path` and registered colors. No
   `requestAnimationFrame` loops, no `filter: blur` on large areas, no huge
   box shadows. Stop looping animations when the box has class `paused`.
8. **Leave room for shadows.** Shadows and glows outside `#box` need
   padding on `body`, or OBS cuts them off.
9. **Fixed size.** The page is always 600 x 200, as in every bundled
   style, so the user can swap styles without resizing the OBS source.
   Long or missing text never changes the size of `#box`.
10. **Readable on any scene.** Text needs strong contrast on the box itself,
    not on whatever is behind the box. Check it with a light and a dark
    cover.

## Size and layout

Every overlay is **600 x 200**, and the Browser source in OBS is set to
that size. The bundled styles share this frame; keep it in new designs:

```css
html, body { margin: 0; width: 600px; height: 200px; background: transparent; overflow: hidden; }
body { box-sizing: border-box; padding: 20px; display: flex; }
.box { width: 100%; height: 100%; box-sizing: border-box; }
```

`#box` fills the 560 x 160 area inside the padding. The 20 px around it is
for shadows and glows: keep them inside it. To make the overlay look
smaller or larger on stream, the user scales the source in OBS; the page
stays 600 x 200.

In OBS, tick **Shutdown source when not visible** so a hidden overlay uses
no CPU.

## Testing outside OBS

A normal browser blocks `fetch` from a `file://` page, so double-clicking
an overlay shows nothing. Serve the folder instead, then open the overlay:

```
python -m http.server 8000
```

Open `http://localhost:8000/widget-mine.html`. To fake a song without the
player, write a `nowplaying.json` by hand in a copy of this folder. Never
edit the player's own copy.

To fake the sound too, set `"playing":true` and `"sound":true` in that
`nowplaying.json` and change its `stamp`, then write `sound.json` with
`"playing":true` and a current `at_ms` (older than 1.5 seconds counts as
stopped). A script can keep rewriting it, for example in PowerShell from
the copied folder:

```
while ($true) {
  $t = [DateTimeOffset]::Now.ToUnixTimeMilliseconds(); $s = $t / 1000
  $b = 0..7 | ForEach-Object { '{0:0.000}' -f ((([math]::Sin($s * (2 + $_)) + 1) / 2) * (1 - $_ / 10)) }
  $beat = '{0:0.000}' -f [math]::Max(0, 1 - ($s % 0.5) * 4)
  $json = '{"playing":true,"level":' + $b[3] + ',"bass":' + $b[0] + ',"mid":' + $b[3] +
    ',"treble":' + $b[6] + ',"beat":' + $beat + ',"bands":[' + ($b -join ',') + '],"at_ms":' + $t + '}'
  [IO.File]::WriteAllText("$PWD\sound.json.tmp", $json)
  Move-Item -Force sound.json.tmp sound.json
  Start-Sleep -Milliseconds 42
}
```
