# Making a skin for the Save Point desktop overlay

This folder belongs to **Save Point**. The desktop overlay is a small window
that floats above every other app and shows the song that is playing. Its
look comes from a **skin**: a folder in here with one of these files, or a
loose `.html` file:

| | `overlay.slint` | `overlay.html` |
| --- | --- | --- |
| Made with | [Slint](https://slint.dev), a small UI language | HTML, CSS, JavaScript, Three.js |
| Good for | cards, bars, text; the lightest option | 3D models, shaders, rich animation |
| Extra memory | a few MB | 100 to 150 MB while it is on the desktop |
| Drawn by | the CPU | the graphics card |
| Works on | every system | Windows with WebView2, once **HTML and 3D skins** is on in Settings |

Choose Slint unless the design needs what only HTML can do. The first part
of this guide is about Slint skins; **HTML skins** have their own section at
the end. "Plan for real data" and "Readable on any background" (under Rules)
apply to both.

Read this file before you make or change a skin, whether you are a person
or an AI agent asked to "make the overlay look like X".

> The player rewrites this file, `savepoint.slint`, `savepoint.js` and `lib`
> at start-up so they always match the app. Keep your notes somewhere else.

## Files in this folder

| File | What it is |
| --- | --- |
| `savepoint.slint` | The data the player gives every skin (the `NowPlaying` global). Import it, never edit it. |
| `save-point/overlay.slint` | Bundled skin in the player's own colors. |
| `minimal/overlay.slint` | Bundled skin: a dark pill with the song on one line. |
| `<your skin>/overlay.slint` | Your own skins. Any folder name works. |
| `<your skin>.html` | Your own HTML skin in a single file. |
| `savepoint.js` | The same data for HTML skins. Load it, never edit it. Appears once HTML skins are on, like the next two. |
| `lib/three.js` | Three.js, for HTML skins. Shared by all of them. |
| `vinyl-3d`, `cassette-3d`, `floppy-3d` | Bundled HTML skins with 3D models. |
| `AGENTS.md` | This file. |

The player writes a bundled skin only when its folder is missing. To get
the original back after editing it, delete its folder and restart Save
Point.

## How to make a new skin

1. Copy the bundled skin closest to what you want into a new folder, for
   example `neon/overlay.slint`. Do not edit a bundled skin in place if you
   may want the original back.
2. Change the design. Keep the `import` line and `export component Overlay`.
3. In Save Point, open **Settings > Desktop overlay**, press **Reload** and
   pick your skin. If it has an error, Settings shows the file, the line and
   the problem, and the overlay keeps the default skin until you fix it.

## The skin file

A skin is one `overlay.slint` written in the [Slint](https://slint.dev)
language. It must:

- import the data: `import { NowPlaying } from "../savepoint.slint";`
- export a component named `Overlay`, usually `inherits Rectangle`;
- give that component a fixed `width` and `height`. The overlay window
  takes exactly that size.

The window itself is transparent: whatever the skin does not paint shows
the desktop underneath. Round corners, shadows and odd shapes all work.
Leave a few pixels of margin for a `drop-shadow-*`, or it gets cut off.

Minimal example:

```slint
import { NowPlaying } from "../savepoint.slint";

export component Overlay inherits Rectangle {
    width: 300px;
    height: 60px;
    border-radius: 12px;
    background: #101820e0;

    Text {
        text: NowPlaying.title;
        color: white;
        font-size: 16px;
        overflow: elide;
    }
}
```

## The data: `NowPlaying`

| Property | Type | Meaning |
| --- | --- | --- |
| `has-track` | bool | A song is loaded. The player hides the overlay when there is none. |
| `playing` | bool | `true` while playing, `false` while paused. |
| `title` | string | Song title. Never empty while a song is loaded. |
| `artist` | string | Artist, or `""` when unknown. |
| `album` | string | Album, or `""` when unknown. |
| `cover` | image | Album cover, 256 x 256. |
| `has-cover` | bool | `false` when the song has no cover: draw a placeholder. |
| `progress` | float | Position from 0 to 1. |
| `has-time` | bool | `false` when the length is unknown: hide the progress bar. |
| `elapsed` | string | Elapsed time, `m:ss`. |
| `duration` | string | Song length, `m:ss`. |
| `remaining` | string | Time left, `-m:ss`. |

The player updates these four times a second while the overlay is shown.

## Sound statistics (optional)

A skin can react to the music itself: grow with the volume, pulse on the
kick drum, draw bars from bass to treble. These are **statistics, not a
ready-made visualizer**: plain numbers the skin turns into whatever the
user asked for.

They are **off unless the skin asks**. Without the line below, the player
measures nothing and sends nothing, so a skin that does not use them costs
nothing. Only add it when the user wants the skin to react to the sound.

```slint
export component Overlay inherits Rectangle {
    init => { NowPlaying.wants-sound = true; }
    // ...
}
```

While a song plays, the player then updates these values `sound-fps`
times a second. Paused or stopped, they fall to 0 and stop updating.

| Property | Type | Meaning |
| --- | --- | --- |
| `wants-sound` | bool | Set it to `true` in `init` to turn the statistics on. |
| `sound-fps` | int | Updates a second: 24 by default, 30 at most. Lower is lighter. |
| `level` | float | Overall loudness, 0 to 1. |
| `bass` | float | Low frequencies (about 40 to 250 Hz), 0 to 1. |
| `mid` | float | Middle frequencies (about 250 Hz to 4 kHz), 0 to 1. |
| `treble` | float | High frequencies (about 4 to 16 kHz), 0 to 1. |
| `bands` | [float] | Eight bands from bass to treble: about 60, 150, 400, 1000, 2400, 5000, 9000 and 14000 Hz, each 0 to 1. |
| `beat` | float | Jumps to 1 on a bass hit (a kick drum), then fades to 0 in about a quarter of a second. |

How to read them:

- Values are already smoothed: they rise fast and fall gently. Use them as
  they are; do not add `animate` on top, it only adds delay.
- They are real measurements, measured before the user's volume. Most music
  is louder in the low bands than in the high ones, so `bass` is usually
  higher than `treble`. That difference is the point: show it as it is, or
  scale a band (`bands[7] * 2`, clamped to 1) only if the user wants even
  bars.
- `bands` always has eight entries. Use as many as the design needs: four
  bars can each take two bands (`max(bands[0], bands[1])`), one glow can
  take just `bass`.

Examples:

```slint
// A cover that grows a little on every kick drum.
Image {
    source: NowPlaying.cover;
    width: 96px * (1 + 0.08 * NowPlaying.beat);
    height: self.width;
}

// Eight bars, bass on the left.
HorizontalLayout {
    spacing: 3px;
    alignment: end;
    for value in NowPlaying.bands: VerticalLayout {
        alignment: end;
        Rectangle {
            width: 6px;
            height: 4px + 36px * value;
            background: #4dd6b0;
        }
    }
}

// A glow that follows the overall loudness.
Rectangle {
    background: #ff6b8b;
    opacity: 0.15 + 0.6 * NowPlaying.level;
}
```

Every update redraws the overlay, so the cost grows with `sound-fps` and
with how much of the skin moves. Keep the moving parts small.

## What the player controls

The player wraps your `Overlay` in its own window and handles:

- the position (a screen corner, or wherever the user drags it);
- the opacity slider in Settings, applied on top of your colors;
- click-through, the shortcut and showing or hiding the overlay.

Do not add your own `Window`: the skin is a component inside the player's.
The skin cannot react to clicks: dragging anywhere on it moves the overlay.

## Rules

1. **Stay light.** The overlay is on screen all the time, often over a
   game. Animate only things that change now and then (a new song, a
   pause), never values the player updates all the time: `animate` on the
   progress bar, the times or the sound statistics never finishes, because
   a new value arrives before it ends, and keeps the window redrawing sixty
   times a second (about 15% of a CPU core even for a tiny skin). Do not
   use `animation-tick()` or an always-running animation unless the user
   asked for continuous motion: every frame is drawn by the CPU, and a
   detailed skin can take half a CPU core for as long as a song plays.
2. **Continuous motion: ask first, then keep the frame rate low.** If the
   design calls for things that keep moving (turning gears, drifting
   particles, a scrolling title), an AI agent must ask the user before
   adding it, saying it costs CPU while the song plays, and offer a still
   version. If they want it:
   - drive it from one `Timer` with an `fps` property at the top of the
     file, **24 by default and never above 30** unless the user asks for
     more;
   - run that timer only while `NowPlaying.playing` is true, so a paused
     or idle overlay costs nothing;
   - mention the `fps` property to the user so they can lower it.

   Reacting to the music (see "Sound statistics") counts as continuous
   motion: ask first, and leave `wants-sound` out of skins that do not
   use it. `sound-fps` replaces the skin's own timer for anything driven
   by the sound.
3. **Small images, drawn at their own size.** Every picture is decoded
   into memory (width x height x 4 bytes) and kept while the overlay is
   on. Export images at the size they appear on screen: a picture drawn
   larger or smaller than its file is rescaled on every frame. Prefer a
   few small images over large sprite sheets.
4. **Everything in the skin folder.** Images and fonts go next to
   `overlay.slint` and are loaded with relative paths:
   `source: @image-url("leaf.png");`, `import "MyFont.ttf";`. Nothing is
   loaded from the internet. Use fonts installed on Windows (Segoe UI,
   Bahnschrift, Consolas...) or ship the font file in the folder.
5. **Plan for real data.** Titles can be 100 characters long and in any
   script. Artist and album can be empty. Covers can be missing. Length can
   be unknown. Use `overflow: elide` on text and never let text change the
   size of the skin.
6. **Readable on any background.** The overlay floats over games, videos
   and white documents. Give text its own background with strong contrast.
7. **Keep the import path.** Import `../savepoint.slint` exactly, from a
   folder right inside this one. Another copy of the file would be a
   different `NowPlaying` that the player never fills.

## Designing with a live preview

The sample values in `savepoint.slint` let you see a skin without the
player:

- **VS Code**: install the Slint extension, open `overlay.slint` and use
  "Show preview".
- **SlintPad** (slintpad.com, in the browser): paste the contents of
  `savepoint.slint` above your skin and remove the `import` line.

Then press **Reload** in Settings to see it in the real overlay.

## Sharing a skin

Put the skin's folder in a `.zip` and share that; a loose `.html` can be
shared as it is. Whoever gets it opens
**Settings > Desktop overlay** and presses **Import**. A `.zip` can hold
several skins, each in its own folder. Leave out `savepoint.slint`,
`savepoint.js` and `lib`: the player has them. The limit is 500 files and
200 MB. Nothing is replaced: a skin whose name is taken gets a number.

# HTML skins

An HTML skin is a normal web page drawn over a see-through window by
WebView2, the web engine that comes with Windows. It can be:

- **a single `.html` file** with any name, right in this folder. It cannot
  load other files, except `savepoint.js` and `lib`: put the styles and code
  inside it, and pictures as `data:` addresses;
- **a folder with an `overlay.html`**, when it needs files of its own
  (pictures, models, fonts). If the folder also has an `overlay.slint`, it is
  a Slint skin.

## Making one

1. In Save Point, open **Settings > Desktop overlay** and turn on **HTML and
   3D skins**. The bundled ones appear in this folder.
2. Save the example below as `my-skin.html` in this folder, or copy
   `vinyl-3d`, `cassette-3d` or `floppy-3d` to a new one.
3. Press **Reload** and pick it. Errors in the page (file, line, problem) are
   shown in Settings.

```html
<!DOCTYPE html>
<html>
<head>
  <meta charset="utf-8">
  <meta name="overlay-size" content="300x60">
  <script src="../savepoint.js"></script>
  <style>
    html, body { margin: 0; overflow: hidden; background: transparent; }
    #card { box-sizing: border-box; width: 300px; height: 60px; padding: 18px;
            border-radius: 12px; background: #101820e0; color: white;
            font: 16px "Segoe UI"; white-space: nowrap; overflow: hidden;
            text-overflow: ellipsis; }
  </style>
</head>
<body>
  <div id="card"></div>
  <script>
    savepoint.on('song', (song) => {
      document.getElementById('card').textContent = song.title;
    });
  </script>
</body>
</html>
```

The page must:

- declare its size in CSS pixels with `<meta name="overlay-size"
  content="WIDTHxHEIGHT">`, at most 2000x2000. The window is exactly that
  size: whatever goes past it, shadows included, is cut off. Without it the
  size is the `width` and `height` in `px` that the page's own CSS gives
  `html` or `body`, or else 480x270;
- load `../savepoint.js` with a plain `<script>` before its own code, or it
  never gets the song. In a loose page, `savepoint.js` works too;
- keep the background of `html` and `body` transparent.

**OBS overlays work here too**, as they are: put a copy of the
`widget-….html` in this folder. The player answers when the page reads
`nowplaying.json` and `cover.png`. Sound statistics (`sound.json`) are the
one thing they do not get here.

No picture is needed: the first time the skin is on the desktop, the player
takes one for Settings, and shows the skin's name until then. To choose it
yourself, add a `preview.png` to the skin's folder (transparent, the declared
size or twice that).

## The data

`savepoint.on('song', listener)` runs when anything about the song changes,
up to four times a second while it plays:

| Field | Type | Meaning |
| --- | --- | --- |
| `playing` | boolean | `false` while paused. |
| `title`, `artist`, `album` | string | The last two are `""` when unknown. |
| `cover`, `hasCover` | string, boolean | Address of the cover for an `<img>` or a texture. It changes with the picture. |
| `progress` | number | Position from 0 to 1. |
| `hasTime` | boolean | `false` when the length is unknown: hide the bar and the times. |
| `elapsed`, `duration`, `remaining` | string | `m:ss`, `m:ss` and `-m:ss`. |

`savepoint.on('sound', listener, { fps: 24 })` gives the statistics described
under "Sound statistics": `level`, `bass`, `mid`, `treble`, `beat` and
`bands` (eight numbers), all 0 to 1. `fps` is 30 at most. The player only
measures the sound for a page that calls this.

`savepoint.animate(draw, { fps: 30 })` is the loop to use for anything that
moves. `draw(seconds)` gets the time since the last frame; return `true` to
go on, `false` to stop. It returns an object whose `wake()` starts it again:

```js
let playing = false;
const loop = savepoint.animate((seconds) => {
  record.rotation.y -= 3.5 * seconds * playing;
  renderer.render(scene, camera);
  return playing;
});
savepoint.on('song', (song) => { playing = song.playing; loop.wake(); });
```

No skin draws more than 60 times a second, HTML or Slint: the player holds
`requestAnimationFrame`, CSS animations and Slint animations to that on any
screen, 144 or 240 Hz included. Aim for 30; it looks the same on a small
overlay and costs half.

Because of that, changing `animation-duration` on a CSS animation that is
already running does nothing: remove the animation and set it again.

## 3D

`<script src="../lib/three.js"></script>` gives a global `THREE` with all of
Three.js r188 plus `THREE.GLTFLoader`, `THREE.RoundedBoxGeometry` and
`THREE.RoomEnvironment`. It is a plain script, not a module.

- Create the renderer with `{ alpha: true, antialias: true, powerPreference:
  'low-power' }` and `setClearColor(0, 0)`.
- Limit the pixel ratio to 2 and update it when `devicePixelRatio` changes:
  the Size setting zooms the page.
- Models: build them in code, or put a `.glb` in the skin folder and load it
  with `GLTFLoader`. Files compressed with Draco, Meshopt or KTX2 do not load.
  Aim for under 50,000 triangles and textures of 1024 px or less.
- Only share models you made or whose license allows it.

## Limits

A skin is code, maybe from a stranger, so the page is shut in:

- **No internet.** No web fonts, no CDN scripts, no web requests, no embedded
  videos or pages. Put every file in the skin folder.
- **Only its own folder** can be read, plus `savepoint.js` and `lib`.
- **It cannot control the player**: no play, pause or skip.
- **No clicks, links or menus.** Pressing anywhere drags the overlay. New
  windows, downloads, the clipboard, the camera and the microphone are off.
- **No `eval` or WebAssembly.**
- Games in **exclusive full screen** hide every overlay. Borderless windows
  do not.
- The position, size, opacity, click-through and shortcut belong to the
  player, as in Slint skins.

## Rules for HTML skins

1. **Stop when nothing moves.** Use `savepoint.animate` and return `false`
   once the song is paused and the motion has settled. No endless CSS
   animations, `setInterval` or your own `requestAnimationFrame` loop.
2. **30 frames a second at most.** The overlay shares the graphics card with
   whatever is under it, often a game. Go lower when it looks fine.
3. **Continuous motion costs power**: an AI agent asks the user before adding
   it, and offers a still version.
4. **Show song text with `textContent`**, never `innerHTML`: tags can hold
   anything.
5. **Do not redraw canvases or textures on every update**, only when what
   they show has changed.

## Designing in a browser

Open `overlay.html` in Chrome or Edge with a double click: `savepoint.js`
notices the player is not there and plays a sample song. Click the page to
pause; add `?paused` to the address to start paused. `.glb` files and
textures loaded from the folder are blocked for pages opened this way; for
those, serve this folder with a local web server, or test in Save Point.
