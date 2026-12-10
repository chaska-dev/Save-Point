//! Development tool: renders the app icon (rounded gradient square with a
//! music note) as PNG and multi-size ICO.
//!
//! Usage: cargo run -p music-core --example make_icon -- <out-dir>

use std::path::PathBuf;

use image::imageops::FilterType;
use image::{DynamicImage, Rgba, RgbaImage};

/// Rendered at 4x and downscaled for smooth (anti-aliased) edges.
const SUPERSAMPLE: u32 = 4;
const BASE_SIZE: u32 = 256;
const ICO_SIZES: &[u32] = &[16, 24, 32, 48, 64, 128, 256];

/// Gradient colors, matching `Palette.accent-gradient` in theme.slint.
const TOP_LEFT: [f32; 3] = [0xb1 as f32, 0x8c as f32, 0xff as f32];
const BOTTOM_RIGHT: [f32; 3] = [0x6f as f32, 0x5c as f32, 0xf3 as f32];

fn main() {
    let out = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    std::fs::create_dir_all(&out).expect("create output dir");

    let big = render(BASE_SIZE * SUPERSAMPLE);
    let icon =
        DynamicImage::ImageRgba8(big).resize_exact(BASE_SIZE, BASE_SIZE, FilterType::Lanczos3);
    icon.save(out.join("app-icon.png")).expect("write png");

    let frames: Vec<image::codecs::ico::IcoFrame<'static>> = ICO_SIZES
        .iter()
        .map(|&size| {
            let scaled = icon
                .resize_exact(size, size, FilterType::Lanczos3)
                .to_rgba8();
            image::codecs::ico::IcoFrame::as_png(
                scaled.as_raw(),
                size,
                size,
                image::ExtendedColorType::Rgba8,
            )
            .expect("encode frame")
        })
        .collect();
    let file = std::fs::File::create(out.join("app-icon.ico")).expect("create ico");
    image::codecs::ico::IcoEncoder::new(file)
        .encode_images(&frames)
        .expect("write ico");
    println!("icons written to {}", out.display());
}

fn render(size: u32) -> RgbaImage {
    let s = size as f32;
    let radius = s * 0.22;
    let mut image = RgbaImage::new(size, size);
    for (x, y, pixel) in image.enumerate_pixels_mut() {
        let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
        if !inside_rounded_rect(fx, fy, s, radius) {
            continue;
        }
        let t = ((fx + fy) / (2.0 * s)).clamp(0.0, 1.0);
        let mut color = [0u8; 3];
        for (i, channel) in color.iter_mut().enumerate() {
            *channel = (TOP_LEFT[i] + (BOTTOM_RIGHT[i] - TOP_LEFT[i]) * t) as u8;
        }
        if inside_note(fx / s, fy / s) {
            color = [255, 255, 255];
        }
        *pixel = Rgba([color[0], color[1], color[2], 255]);
    }
    image
}

fn inside_rounded_rect(x: f32, y: f32, size: f32, radius: f32) -> bool {
    let cx = x.clamp(radius, size - radius);
    let cy = y.clamp(radius, size - radius);
    (x - cx).powi(2) + (y - cy).powi(2) <= radius * radius
}

/// Two eighth notes joined by a slanted beam, in unit coordinates.
fn inside_note(u: f32, v: f32) -> bool {
    let head = |cx: f32, cy: f32| ((u - cx) / 0.095).powi(2) + ((v - cy) / 0.075).powi(2) <= 1.0;
    let stem =
        |x: f32, top: f32, bottom: f32| (x - 0.035..=x).contains(&u) && (top..=bottom).contains(&v);
    // Beam from (0.38, 0.27) to (0.73, 0.21), thickness 0.07.
    let beam = {
        let (x0, y0, x1, y1) = (0.345, 0.27, 0.73, 0.21);
        let t = (u - x0) / (x1 - x0);
        let top = y0 + (y1 - y0) * t;
        (0.0..=1.0).contains(&t) && (top..=top + 0.07).contains(&v)
    };
    head(0.30, 0.70)
        || head(0.645, 0.64)
        || stem(0.38, 0.27, 0.70)
        || stem(0.73, 0.21, 0.64)
        || beam
}
