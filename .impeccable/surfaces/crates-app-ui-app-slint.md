---
version: 1
slug: "crates-app-ui-app-slint"
primary_target: "crates/app/ui/app.slint"
related_targets: []
---

# Surface: desktop app shell and library views

Scope: the whole Slint UI (sidebar rail, Home, Songs, Albums, Artists, Favorites, Playlists, detail pages, Queue, Import, Settings, transport). Mode: Operate.

Task: the owner opens the app, picks a playlist or album by its cover, presses play, then leaves the app in the background. Must keep: dark theme, large covers, the narrow icon sidebar. Must avoid: empty or cold screens, looking like Spotify, flat and boring. Constraints: exe < 100 MB (relaxed from 15 MB on 2026-12-13), idle RAM < 60 MB, 60 fps at 10k songs; bundled fonts allowed if the owner approves the download.

New capability: custom cover image per playlist, stored in the app only.

## Direction contract

THESIS: The library is the music room of a game: menu windows, a selection cursor and numbered tracks. Refuses the category default of a black canvas with a card grid and a green play button, and the incumbent purple glow glass.

OWN-WORLD: Deep indigo ground on one fixed tonal ramp; menu windows with a double hairline frame and small corners; warm parchment text; one gold reserved for the cursor, the playing row and progress; every other color comes only from cover art. Numbers set as No.001 and m:ss in a monospaced face.

STORY: The owner sees their collections as framed covers, moves the gold cursor to one, opens it as a numbered track list in its own window, and plays. Whatever plays is announced in a game text box.

FIRST VIEWPORT: Home at any width: a wide window with the last played collection (large cover framed at left, its numbered tracks at right, Play on the frame), then a shelf of collection covers (playlists first, then albums) whose columns stretch to fill the width; the icon rail at left; the transport as a window strip along the bottom. Signature interaction: the gold cursor glides between rows and covers on hover and arrow keys.

FORM: Music Room (game sound test menu), position 1 on the ordered list (pick card), seed key 8f51c944.

FINISH: unreviewed and undocumented is unfinished; this build ends with the finish review, the verdict, DESIGN.md, and every shipping raster carrying its provenance
