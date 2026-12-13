//! Development tool: renders the app icon (the gold menu cursor pointing at
//! a record, on an indigo plate with the menu-window double frame) as PNG
//! and multi-size ICO.
//!
//! Usage: cargo run -p music-core --example make_icon -- <out-dir>

use std::path::PathBuf;

use image::imageops::FilterType;
use image::{DynamicImage, Rgba, RgbaImage};

/// Rendered at 4x and downscaled for smooth (anti-aliased) edges.
const SUPERSAMPLE: u32 = 4;
const BASE_SIZE: u32 = 256;
const ICO_SIZES: &[u32] = &[16, 24, 32, 48, 64, 128, 256];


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
    let mut image = RgbaImage::new(size, size);
    for (x, y, pixel) in image.enumerate_pixels_mut() {
        let (u, v) = ((x as f32 + 0.5) / s, (y as f32 + 0.5) / s);
        if let Some(color) = shade(u, v) {
            *pixel = Rgba([color[0], color[1], color[2], 255]);
        }
    }
    image
}

/// Color of the logo at unit coordinates, or `None` outside the plate.
fn shade(u: f32, v: f32) -> Option<[u8; 3]> {
    if !inside_rounded_rect(u, v, 0.0, PLATE_RADIUS) {
        return None;
    }
    // Plate: indigo, lit from the top.
    let mut color = mix(PLATE_TOP, PLATE_BOTTOM, v);

    // Menu-window double frame.
    if on_frame(u, v, FRAME_OUTER_INSET, FRAME_OUTER_WIDTH) {
        color = FRAME_OUTER;
    } else if on_frame(u, v, FRAME_INNER_INSET, FRAME_INNER_WIDTH) {
        color = FRAME_INNER;
    }

    // Record: dark vinyl with two grooves, a lit rim, the gold label and
    // the spindle hole.
    let r = ((u - DISC_CENTER.0).powi(2) + (v - DISC_CENTER.1).powi(2)).sqrt();
    if r <= DISC_RADIUS {
        color = if r <= HOLE_RADIUS {
            VINYL
        } else if r <= LABEL_RADIUS {
            GOLD
        } else if r >= DISC_RADIUS - RIM_WIDTH {
            RIM
        } else if GROOVES.iter().any(|g| (r - g).abs() <= GROOVE_WIDTH / 2.0) {
            GROOVE
        } else {
            VINYL
        };
    }

    // The gold menu cursor pointing at the record, with a soft shadow.
    if inside_cursor(u, v) {
        color = GOLD;
    } else if inside_cursor(u - SHADOW_OFFSET, v - SHADOW_OFFSET) && r > DISC_RADIUS {
        color = mix(color, SHADOW, 0.6);
    }
    Some(rgb(color))
}

// Palette, matching the default scheme in theme.slint.
const PLATE_TOP: [f32; 3] = [0x1d as f32, 0x2a as f32, 0x52 as f32];
const PLATE_BOTTOM: [f32; 3] = [0x0a as f32, 0x10 as f32, 0x24 as f32];
const FRAME_OUTER: [f32; 3] = [0x4a as f32, 0x5e as f32, 0x9c as f32];
const FRAME_INNER: [f32; 3] = [0x34 as f32, 0x47 as f32, 0x7f as f32];
const VINYL: [f32; 3] = [0x07 as f32, 0x0b as f32, 0x1a as f32];
const GROOVE: [f32; 3] = [0x1d as f32, 0x2a as f32, 0x52 as f32];
const RIM: [f32; 3] = [0x34 as f32, 0x47 as f32, 0x7f as f32];
const GOLD: [f32; 3] = [0xf2 as f32, 0xc1 as f32, 0x4e as f32];
const SHADOW: [f32; 3] = [0x03 as f32, 0x06 as f32, 0x12 as f32];

// Geometry in unit coordinates (the icon is 1 x 1).
const PLATE_RADIUS: f32 = 0.22;
const FRAME_OUTER_INSET: f32 = 0.05;
const FRAME_OUTER_WIDTH: f32 = 0.014;
const FRAME_INNER_INSET: f32 = 0.08;
const FRAME_INNER_WIDTH: f32 = 0.009;
const DISC_CENTER: (f32, f32) = (0.615, 0.5);
const DISC_RADIUS: f32 = 0.25;
const RIM_WIDTH: f32 = 0.012;
const GROOVES: [f32; 2] = [0.205, 0.165];
const GROOVE_WIDTH: f32 = 0.01;
const LABEL_RADIUS: f32 = 0.1;
const HOLE_RADIUS: f32 = 0.022;
const SHADOW_OFFSET: f32 = 0.018;
/// The cursor icon's outline (icons/cursor.svg, 24 x 24 units), placed so
/// its tip stops just short of the record.
const CURSOR: [(f32, f32); 4] = [(4.0, 3.5), (21.0, 12.0), (4.0, 20.5), (8.2, 12.0)];
const CURSOR_LEFT: f32 = 0.165;
const CURSOR_SCALE: f32 = 0.0112;

fn inside_cursor(u: f32, v: f32) -> bool {
    let points = CURSOR.map(|(x, y)| {
        (
            CURSOR_LEFT + (x - 4.0) * CURSOR_SCALE,
            DISC_CENTER.1 + (y - 12.0) * CURSOR_SCALE,
        )
    });
    // Even-odd ray casting (the outline is concave).
    let mut inside = false;
    for i in 0..points.len() {
        let (x0, y0) = points[i];
        let (x1, y1) = points[(i + 1) % points.len()];
        if (y0 > v) != (y1 > v) && u < x0 + (v - y0) * (x1 - x0) / (y1 - y0) {
            inside = !inside;
        }
    }
    inside
}

/// On the outline of a rounded rect inset by `inset`, `width` thick.
fn on_frame(u: f32, v: f32, inset: f32, width: f32) -> bool {
    let radius = PLATE_RADIUS - inset;
    inside_rounded_rect(u, v, inset, radius) && !inside_rounded_rect(u, v, inset + width, radius - width)
}

fn inside_rounded_rect(u: f32, v: f32, inset: f32, radius: f32) -> bool {
    let (lo, hi) = (inset + radius, 1.0 - inset - radius);
    if u < inset || v < inset || u > 1.0 - inset || v > 1.0 - inset {
        return false;
    }
    let cx = u.clamp(lo, hi);
    let cy = v.clamp(lo, hi);
    (u - cx).powi(2) + (v - cy).powi(2) <= radius * radius
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t)
}

fn rgb(c: [f32; 3]) -> [u8; 3] {
    c.map(|x| x.round().clamp(0.0, 255.0) as u8)
}
