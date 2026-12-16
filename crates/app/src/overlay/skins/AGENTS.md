# Making a skin for the Save Point desktop overlay

This folder belongs to **Save Point**. The desktop overlay is a small window
that floats above every other app and shows the song that is playing. Its
look comes from a **skin**: a folder in here with an `overlay.slint` file.

Read this file before you make or change a skin, whether you are a person
or an AI agent asked to "make the overlay look like X".

> The player rewrites this file and `savepoint.slint` at start-up so they
> always match the app. Keep your notes somewhere else.

## Files in this folder

| File | What it is |
| --- | --- |
| `savepoint.slint` | The data the player gives every skin (the `NowPlaying` global). Import it, never edit it. |
| `save-point/overlay.slint` | Bundled skin in the player's own colors. |
| `minimal/overlay.slint` | Bundled skin: a dark pill with the song on one line. |
| `<your skin>/overlay.slint` | Your own skins. Any folder name works. |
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
