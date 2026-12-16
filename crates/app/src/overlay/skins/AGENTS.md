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

## What the player controls

The player wraps your `Overlay` in its own window and handles:

- the position (a screen corner, or wherever the user drags it);
- the opacity slider in Settings, applied on top of your colors;
- click-through, the shortcut and showing or hiding the overlay.

Do not add your own `Window`: the skin is a component inside the player's.
The skin cannot react to clicks: dragging anywhere on it moves the overlay.

## Rules

1. **Stay light.** The overlay is on screen all the time, often over a
   game. Animate on changes only (`animate width { ... }` on the progress
   bar is fine). Do not use `animation-tick()` or an always-running
   animation unless the user asked for continuous motion: every frame is
   drawn by the CPU, and at sixty frames a second a detailed skin can take
   half a CPU core for as long as a song plays.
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
