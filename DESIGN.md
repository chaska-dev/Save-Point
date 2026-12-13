---
name: Save Point
description: A local music player dressed as the music room of a game.
colors:
  ink-0: "#070b1a"
  ink-1: "#0a1024"
  ink-2: "#0e1630"
  ink-3: "#131c3c"
  ink-4: "#182348"
  ink-5: "#1d2a52"
  ink-6: "#26356a"
  ink-7: "#34477f"
  ink-8: "#4a5e9c"
  menu-fill-top: "#1a2550"
  menu-fill-bottom: "#131c3e"
  menu-solid: "#172147"
  menu-shadow: "#03061280"
  parchment: "#ece6d6"
  parchment-bright: "#fff8e8"
  text-secondary: "#aeb5cc"
  text-muted: "#8a94b6"
  icon-idle: "#7c88ae"
  icon-hover: "#d3d6e2"
  gold: "#f2c14e"
  gold-soft: "#f2c14e14"
  selection: "#f2c14e59"
  input-focus: "#ece6d6b3"
  button-border-hover: "#ece6d680"
  hover-overlay: "#ffffff0d"
  pressed-overlay: "#ffffff17"
  row-hover: "#ffffff0a"
  cover-shade: "#070b1a99"
  success: "#8fd6a8"
  danger: "#ff8a80"
  error-text: "#ffd6d1"
  error-border: "#ff8a8066"
typography:
  display:
    fontFamily: "Bahnschrift, Segoe UI, sans-serif"
    fontSize: "36px"
    fontWeight: 600
  headline:
    fontFamily: "Bahnschrift, Segoe UI, sans-serif"
    fontSize: "28px"
    fontWeight: 600
  title:
    fontFamily: "Bahnschrift, Segoe UI, sans-serif"
    fontSize: "20px"
    fontWeight: 600
  subtitle:
    fontFamily: "Bahnschrift, Segoe UI, sans-serif"
    fontSize: "16px"
    fontWeight: 600
  body:
    fontFamily: "Segoe UI Variable Text, Segoe UI, sans-serif"
    fontSize: "14px"
    fontWeight: 400
  body-strong:
    fontFamily: "Segoe UI Variable Text, Segoe UI, sans-serif"
    fontSize: "14px"
    fontWeight: 600
  label:
    fontFamily: "Segoe UI Variable Text, Segoe UI, sans-serif"
    fontSize: "12px"
    fontWeight: 400
  number:
    fontFamily: "Consolas, monospace"
    fontSize: "12px"
    fontWeight: 400
rounded:
  tiny: "2px"
  small: "3px"
  medium: "4px"
  window: "6px"
spacing:
  xxs: "2px"
  xs: "4px"
  sm: "8px"
  md: "12px"
  lg: "16px"
  xl: "24px"
  xxl: "32px"
  xxxl: "48px"
components:
  menu-window:
    backgroundColor: "{colors.menu-fill-top}"
    textColor: "{colors.parchment}"
    rounded: "{rounded.window}"
    padding: "24px"
  text-box:
    backgroundColor: "{colors.menu-solid}"
    textColor: "{colors.parchment}"
    rounded: "{rounded.window}"
    padding: "16px 24px 16px 16px"
    width: "440px"
  button-primary:
    backgroundColor: "{colors.parchment}"
    textColor: "{colors.ink-2}"
    typography: "{typography.body-strong}"
    rounded: "{rounded.small}"
    padding: "0 16px 0 12px"
    height: "34px"
  button-primary-hover:
    backgroundColor: "{colors.parchment-bright}"
  button-secondary:
    backgroundColor: "transparent"
    textColor: "{colors.parchment}"
    typography: "{typography.body-strong}"
    rounded: "{rounded.small}"
    padding: "0 16px 0 12px"
    height: "34px"
  button-secondary-hover:
    backgroundColor: "{colors.hover-overlay}"
  play-button:
    backgroundColor: "{colors.parchment}"
    textColor: "{colors.ink-2}"
    rounded: "{rounded.medium}"
    size: "40px"
  play-button-hover:
    backgroundColor: "{colors.parchment-bright}"
  icon-button:
    backgroundColor: "transparent"
    textColor: "{colors.icon-idle}"
    rounded: "{rounded.small}"
    size: "32px"
  icon-button-hover:
    backgroundColor: "{colors.hover-overlay}"
    textColor: "{colors.icon-hover}"
  search-field:
    backgroundColor: "{colors.ink-0}"
    textColor: "{colors.parchment}"
    typography: "{typography.body}"
    rounded: "{rounded.small}"
    padding: "0 16px"
    height: "40px"
    width: "320px"
  song-row:
    backgroundColor: "transparent"
    textColor: "{colors.parchment}"
    typography: "{typography.body}"
    rounded: "{rounded.small}"
    padding: "0 8px"
    height: "44px"
  song-row-hover:
    backgroundColor: "{colors.row-hover}"
  song-row-playing:
    backgroundColor: "{colors.gold-soft}"
    textColor: "{colors.gold}"
  cover-card:
    backgroundColor: "{colors.ink-6}"
    textColor: "{colors.parchment}"
    typography: "{typography.body-strong}"
    rounded: "{rounded.tiny}"
    width: "200px"
  rail:
    backgroundColor: "{colors.ink-0}"
    textColor: "{colors.icon-idle}"
    width: "64px"
  transport-bar:
    backgroundColor: "{colors.menu-fill-top}"
    textColor: "{colors.parchment}"
    padding: "4px 24px 0 24px"
    height: "76px"
  toggle-on:
    backgroundColor: "{colors.parchment}"
    rounded: "{rounded.small}"
    width: "40px"
    height: "22px"
  toggle-off:
    backgroundColor: "{colors.ink-6}"
    rounded: "{rounded.small}"
    width: "40px"
    height: "22px"
---

# Design System: Save Point

## Overview

**Creative North Star: "The Music Room"**

The library is the sound test menu of a game. Collections sit as framed covers on a deep indigo ground; opening one gives a numbered track list inside its own menu window; a gold pointer glides between rows, covers and rail entries; whatever starts playing is announced in a game text box that types itself on and closes by itself. The chrome is quiet and nocturnal so that cover art supplies every other color on screen.

Density is that of a desktop tool, not a poster: 44px rows, a 64px icon rail, a 76px transport strip, and type that tops out at 36px. Depth comes from a top-lit window fill, a double hairline frame and one soft drop shadow, never from glass, glow or blur. The system refuses the category default of a black canvas with a card grid and a green play button, and the earlier purple glow glass.

Everything is drawn by Slint's software renderer (chosen because the GPU renderer cost roughly 150 MB of idle RAM against roughly 27 MB). Effects must be cheap to rasterize, and anything time-driven runs only while it is visible.

**Key Characteristics:**
- One fixed indigo tonal ramp (ink-0 to ink-8) builds every surface, rule and frame.
- Menu windows: top-lit gradient fill, double hairline frame, small corners, soft shadow.
- Warm parchment text and primary plates; gold only for cursor, playing song and progress.
- Numbers in a monospaced face: No.001 track numbers, m:ss times.
- The gold cursor is the selection device everywhere: rows, covers, rail.

## Colors

A cold, single-hue indigo night with warm parchment type and one rationed gold.

### Primary
- **Cartridge Gold** (gold): the selection cursor (pointer glyph and the 2px cover frame), the song that is playing (title, duration, play/pause marker and the faint gold-soft row wash), and progress (song progress fill, library scan bar, import bars). The text-selection highlight in inputs is its translucent form (selection). Nothing else is gold.

### Neutral
- **Night Indigo ramp** (ink-0 to ink-8): ink-1 is the window ground; ink-0 is the rail and input wells; ink-4 is the scroll rail; ink-5 the rail divider and scan track; ink-6 rules, input borders, slider tracks, off toggles and avatar plates; ink-7 the inner frame hairline, secondary button borders and cover frames; ink-8 the outer frame hairline, the resting scroll thumb and disabled icons. ink-2 doubles as the dark ink set on parchment plates.
- **Menu Fill** (menu-fill-top to menu-fill-bottom, 180deg): the top-lit gradient inside every menu window and the transport strip.
- **Menu Solid** (menu-solid): the flat fill for boxes whose content is revealed by a wipe (the text box and the rail label).
- **Parchment** (parchment): primary text, primary button and play key plates, on toggles, slider level and knob, active icons. Hovered plates brighten to parchment-bright.
- **Faded Ink** (text-secondary, text-muted): artists, subtitles and album column in secondary; track numbers, idle durations and placeholders in muted.
- **Pewter** (icon-idle, icon-hover): icons at rest and under the mouse.
- **Overlays** (hover-overlay, pressed-overlay, row-hover): white at 4-9% alpha laid over any surface for hover and press.

### Status
- **Status set** (success, danger, error-text, error-border): import results, error toasts and the danger confirm state of a button. Used only to report an outcome, never as decoration.

### Named Rules
**The One Gold Rule.** Gold means "here", "now playing" or "how far". If a new element is none of those, it is not gold.

**The Cover Art Rule.** The chrome has no hue of its own beyond indigo and parchment; every other color on screen comes from cover art.

## Typography

**Display Font:** Bahnschrift (with Segoe UI)
**Body Font:** Segoe UI Variable Text (with Segoe UI)
**Label/Mono Font:** Consolas (numbers only)

**Character:** A condensed-leaning DIN-style face for window and section titles over a calm Windows reading face; Consolas sets every number so columns of No.001 and 3:07 line up like a sound test list. All three are Windows system faces; the display face is an interim stand-in pending the owner's approval to download a bundled display face (the size budget now allows it).

### Hierarchy
- **Display** (600, 36px): the view name in the header at full size; drops to Headline when compact.
- **Headline** (600, 28px): the featured collection title on Home, detail page titles, welcome window; drops to Title when compact.
- **Title** (600, 20px): section headers (Collections), Settings and Import headings, empty states.
- **Subtitle** (600, 16px, display face): the text box announcement line and artist initials on avatar plates.
- **Body** (400, 14px): song titles, album column, inputs; Body Strong (600, 14px) for buttons, cover titles, now-playing title and the playing row.
- **Label** (400, 12px): artists under titles, card captions, scan status.
- **Number** (400, 12px, Consolas): track numbers formatted as three digits (No.001 on Home, 001 in lists under a "No." header) and m:ss durations.

### Named Rules
**The Counter Rule.** Every track number and time is set in the number face and zero-padded to three digits; never in the body face.

## Layout

A fixed 64px icon rail at left, a content column, and the transport strip across the full width at the bottom. The content column pads 32px (24px when compact) with 24px between header, windows and shelves. The spacing scale is 2 / 4 / 8 / 12 / 16 / 24 / 32 / 48px; 24px is the default gap between windows, cards and grid gutters, 8px between rows of controls.

Responsive behavior is driven by the window, not by views:
- **Compact** applies when the window is narrower than 1100px or shorter than 860px: header and feature titles drop one step, the content padding drops to 24px, the feature cover shrinks from 280px to 160px and detail covers from 240px to 140px, and Home shows 4 featured rows instead of 5.
- **The transport collapses only on width** (below 1100px); a short but wide window keeps the full strip.
- **The album column** of song lists is hidden when the window is narrower than 940px; title and album otherwise share the row 3:2 by stretch, so rows and header always align.
- **Cover grids** compute their column count from a 200px target cover plus the 24px gutter, then stretch the covers to fill the row exactly; no ragged right edge, no fixed card width.
- The transport keeps bounded sides (now playing 140-340px) and centers the keys and progress in up to 620px of the middle.
- Minimum window is 760 x 560px; default 1280 x 800px.

Scroll bars are custom: a ScrollBar component is laid over every ListView and ScrollView whose built-in bar is turned off (always-off policy). It is a 3px indigo rail whose thumb widens to 7px and turns parchment under the mouse, inside a 12px hit area, with a 16px gutter kept between content and bar. Song lists are virtualized so 10,000+ rows scroll at 60 fps.

## Elevation & Depth

Depth is layered and framed, not lifted. The window ground is flat ink-1; menu windows sit above it on a top-lit gradient with a double hairline frame and one soft shadow; the rail sits below it on ink-0. There is no glass, blur, glow or neon.

### Shadow Vocabulary
- **Window shadow** (offset 0 6px, blur 18px, menu-shadow): every menu window (including the sort menu), the text box and toasts.
- **Label shadow** (offset 0 3px, blur 9px, menu-shadow): the small rail label beside the rail; half the window shadow.

### Named Rules
**The Double Frame Rule.** A menu window is outlined by two 1px hairlines 4px apart: the outer in ink-8 on the 6px corner, the inner in ink-7 on a 4px corner. The transport strip carries the same pair as two rules along its top edge. A panel without the double frame is not a window.

## Shapes

Small, firm corners: 2px for covers and their gold cursor frame, 3px for buttons, inputs, rows and toggles, 4px for the play key, rail items and the inner frame, 6px for menu windows, the text box and toasts. Nothing is a pill; the only full rounding is the scroll thumb and the slider knob. Covers are square, clipped, and always carry a 1px ink-7 hairline frame; a missing cover becomes an indigo gradient plate with a disc icon.

## Components

### Buttons
Plates, not pills.
- **Shape:** gently squared (3px); height 34px; 12px left and 16px right padding with an optional 16px icon.
- **Primary:** a parchment plate with dark ink-2 text and icon; brightens to parchment-bright on hover.
- **Secondary:** transparent with a 1px ink-7 border and parchment text; the border warms to half-parchment and a white 5% overlay appears on hover, 9% when pressed. Danger confirmation turns the border, icon and text to the status set.
- **Play key:** a 40px parchment square (4px) with a dark glyph; the only filled control on the transport.
- **Icon button:** 32px, transparent, pewter glyph; hover overlay and brighter glyph. A toggled state shows the glyph in parchment with a short 2px bar beneath.
- **Disabled:** 40% opacity; pressed plates drop to 85%. Transitions run 120ms.

### Cards / Containers
- **Menu window:** top-lit fill, double frame, 6px corners, 24px padding (32px for welcome and empty states), window shadow.
- **Cover card:** a square cover at the grid's computed size with the title (Body Strong) and an artist and year line (Label) below. On hover or keyboard selection a 2px gold frame fades onto the cover and the cursor glides in before the title, which slides right to make room (160ms, ease-out-quart). Opening the card leads to its page; there is no quick-play key on the cover.

### Inputs / Fields
- **Search field:** a 40px ink-0 well with a 1px ink-6 border and 3px corners, 16px side padding, pewter search glyph; up to 320px wide, shrinking to 180px.
- **Focus:** the border turns parchment at 70% and the glyph brightens; text selection is translucent gold.

### Navigation
- **Rail:** 64px ink-0 column with a 1px ink-5 divider, a framed disc mark at top, 44px entries spaced 8px, settings pinned at the bottom. Icons are pewter at rest, brighter on hover, parchment when current. No background marks the current entry: the gold cursor alone rests beside it and glides to whatever entry is under the mouse. The section name appears in a small menu-solid label beside the rail on hover.

### Song List
- **Placement:** the Songs, Artists, Favorites, Search and Queue lists sit straight on the window ground, without a menu window: a column header and an ink-6 rule, then the rows. Their top and bottom edges fade into ink-1 over 40px, and only on the side where rows are hidden. A list inside a page window (album, artist, playlist) keeps the window and has no fade.
- **Rows:** 44px, 3px corners, 8px side padding: cursor slot (18px), number (44px, number face), title over artist, optional album column, actions (104px), duration (52px, number face).
- **States:** hover or keyboard selection gives a 4% white wash and the gold cursor; hover turns the number into a play key (pause on the playing song) and reveals Play next, Favorite and Add to queue icon buttons in place of the favorite marker. A double click or Enter also plays. The playing song gets the gold-soft wash, a gold play or pause glyph instead of its number, and its title and duration in gold.
- **Reordering:** in the Songs view and the queue a row is dragged after a 6px move: it dims to 45%, a 2px gold line shows where it will land, and the list scrolls by itself while the pointer sits within 56px of an edge. Alt+Up / Alt+Down move the selected song. Dragging in the Songs view switches its order to Custom, which is kept.

### Transport Strip
A 76px window strip along the bottom with the double rule on its top edge: a 48px cover with title and artist at left, previous / play / next keys over a gold progress slider with m:ss times in the center, favorite and volume at right. The volume level is parchment, not gold. Below 1100px wide, the keys and volume compact. The cover and title area is a key: under the mouse it gets the 4% wash and a chevron, and a click opens or closes the expanded now playing.

### Expanded Now Playing
Laid over the content column (the rail and the transport strip stay) on the flat ground, sliding up 24px and fading in over 200ms. A "Now playing" display title with a close chevron, then the song centered at left: a cover up to 400px (never under 160px, sized to the window), the title in Headline display face over the artist line, and the favorite key. At right, when the window is at least 980px wide, a 440px queue column with the same draggable rows as the Queue view, scrolled to the playing song. Esc, the close chevron, the transport strip or the rail close it. Its full-quality cover is decoded only while it is open.

### Text Box (signature)
A 440px menu-solid box with the double frame and window shadow, a 48px cover and the song title (Subtitle, display face) over the artist. When a new song starts it fades in (200ms), the lines are revealed left to right by a 900ms wipe, a gold continue marker blinks at 530ms, and the box closes after 4.2s or on click. Its timers run only while the box is open, so it costs nothing at idle.

### Toggle
A 40 x 22px squared switch (3px): ink-6 with a parchment knob when off, a parchment plate with a dark knob when on; the knob slides in 200ms.

### Slider
A 4px ink-6 track with a filled level and a 10px round parchment knob in a 16px hit area. Fill is gold for song progress, parchment for volume.

## Do's and Don'ts

### Do:
- **Do** take every color, size, radius, spacing and duration from `crates/app/ui/theme.slint`; no literals in components or views.
- **Do** frame every panel as a menu window: double hairline (ink-8 outer, ink-7 inner, 4px gap) over the top-lit fill.
- **Do** mark selection with the gold cursor glyph (and the 2px gold frame on covers), gliding in 160ms with ease-out-quart.
- **Do** set track numbers and times in Consolas, zero-padded (No.001, 3:07).
- **Do** let cover grids aim at 200px covers and stretch to fill the row.
- **Do** lay the custom ScrollBar over every scrolling view with the built-in bar turned off.
- **Do** keep animations and timers cheap for the software renderer, and stop any timer while its element is hidden.

### Don't:
- **Don't** use gold for anything but the cursor, the playing song and progress; volume, toggles and primary buttons are parchment.
- **Don't** add a hover quick-play key on covers; a cover opens its page, and play happens there or from the list.
- **Don't** introduce hues of the chrome's own beyond indigo, parchment and gold; color comes from cover art.
- **Don't** use pill shapes, large radii, glass, blur, glow or neon; corners stay between 2px and 6px.
- **Don't** mark the current rail entry with a fill or highlight bar; the cursor alone marks it.
- **Don't** fall back to the platform scroll bar or to a black canvas with a green play button.
- **Don't** treat Bahnschrift as part of the identity; the display role is waiting for a bundled face the owner approves.
