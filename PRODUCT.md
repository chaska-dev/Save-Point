# Product

<!-- impeccable:product-schema 1 -->

## Platform

desktop

Native Windows desktop app (Rust + Slint). Windows is the primary target; no web technology of any kind.

## Users

One person: the owner, on their own PC. They listen to their local music library and to YouTube / YouTube Music playlists they import into it. There is no second audience to design for.

## Product Purpose

A local, ultralight, installable music player that opens near-instantly, stays out of the way while music plays, and turns YouTube playlists into a clean local library (max audio quality, no re-encoding, proper tags and covers).

## Positioning

A native player that is genuinely light: no Electron, no WebView, no browser engine. It owns the user's music as plain local files and keeps imported playlists exactly as they were on YouTube, without duplicate downloads.

## Operating Context

- Desktop window that the user resizes freely: maximized, half screen, or small.
- Typical session: pick an album, playlist or favorites, press play, then the app sits in the background; the transport bar and media keys do most of the work.
- Import flow: paste a playlist link, watch progress, the playlist appears in its original order.
- Library sizes up to 10,000+ songs.

## Capabilities and Constraints

- Views: Home, Songs, Albums, Artists, Favorites, Playlists, Queue, Import, Settings; album, artist and playlist detail pages; search.
- Import uses an external `yt-dlp` and `ffmpeg` only when the user starts it.
- Hard limits: exe < 100 MB (relaxed from 15 MB on 2026-12-13; bundled fonts or assets are fine when they earn their place), idle RAM < 60 MB, near-instant start, 60 fps scrolling with 10k+ songs.
- Code style: identifiers and comments in English; every style value lives in `crates/app/ui/theme.slint`.
- Custom covers: confirmed for playlists only. Stored inside the app (database / app data), never written into music files.

## Brand Commitments

Name "Save Point" (renamed from "Music" on 2026-12-13). Logo: the gold menu cursor pointing at a record on an indigo plate with the double menu frame, rendered by `crates/core/examples/make_icon.rs`.

## Evidence on Hand

- Real library used for testing: the 78-song "Games" playlist imported from YouTube.
- No logos, screenshots for marketing, testimonials or external content; none should be invented.

## Product Principles

1. Light before rich: every feature must fit the size and memory budget.
2. The music is the content: covers and titles lead, chrome recedes.
3. The user's files are theirs: the app never modifies music files except to clean tags of songs it imported.
4. Imports are faithful: what was on YouTube is what ends up in the app, in the same order.
