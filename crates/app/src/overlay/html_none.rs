//! HTML skins need WebView2, so they only exist on Windows. Elsewhere they
//! are never offered and no page is ever opened.

use std::path::{Path, PathBuf};

use music_core::audio::levels::SoundStats;
use slint::{Rgba8Pixel, SharedPixelBuffer};

use super::Feed;
use super::sound::SoundTarget;

#[allow(dead_code)]
pub enum Message {
    Loaded,
    Ready,
    Drag,
    Sound(i32),
    Error(String),
}

pub fn available() -> bool {
    false
}

/// Cannot be created.
pub enum Page {}

impl Page {
    pub fn open(
        _window: &slint::Window,
        _dir: &Path,
        _skin: &str,
        _engine_data: PathBuf,
        _on_message: impl Fn(Message) + 'static,
    ) -> Result<Self, String> {
        Err("not available on this system".into())
    }

    pub fn set_ready(&self) {}

    pub fn take_picture(&self, _file: &Path, _done: impl FnOnce(bool) + 'static) -> bool {
        false
    }

    pub fn set_sound_fps(&self, _fps: i32) {}
    pub fn set_scale(&self, _scale: f32) {}
    pub fn set_opacity(&self, _opacity: f32) {}
    pub fn set_shown(&self, _shown: bool) {}
    pub fn set_cover(&self, _pixels: Option<SharedPixelBuffer<Rgba8Pixel>>) {}
    pub fn send_song(&self, _song: &Feed) {}
}

impl SoundTarget for Page {
    fn wanted_fps(&self) -> Option<i32> {
        None
    }

    fn send(&self, _old: &SoundStats, _next: &SoundStats) {}
}
