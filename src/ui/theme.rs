//! The SeEx palette and font plumbing.
//!
//! The colour functions carry the same values the egui front end used
//! (`src/main.rs`), only expressed as GPUI [`Rgba`] instead of `Color32`, so the
//! ported pages come out pixel-for-pixel the same.

use gpui_kit::*;
use std::sync::atomic::{AtomicBool, Ordering};

/// egui drew at 24pt for a 32px row; GPUI measures in pixels, so keep the same
/// reduction the old UI applied to every font size it asked for. The result is
/// rounded to whole pixels: a fractional size rasterises with blurry stems.
pub const FONT_SCALE_FROM_CURRENT: f32 = 0.75;

static DARK_MODE: AtomicBool = AtomicBool::new(false);

/// Corner radii. Every rectangle in the window - controls, rows and cards -
/// uses one of these, in the rounded style Windows 11 and macOS share.
pub const RADIUS_SM: f32 = 6.0;
pub const RADIUS_MD: f32 = 8.0;
pub const RADIUS_LG: f32 = 10.0;

pub fn set_dark_mode(dark: bool) {
    DARK_MODE.store(dark, Ordering::Relaxed);
}

pub fn is_dark_mode() -> bool {
    DARK_MODE.load(Ordering::Relaxed)
}

pub fn detect_dark_mode() -> bool {
    matches!(dark_light::detect(), Ok(dark_light::Mode::Dark))
}

pub fn scaled_font(size: f32) -> f32 {
    (size * FONT_SCALE_FROM_CURRENT).round()
}

fn rgb8(r: u8, g: u8, b: u8) -> Rgba {
    rgb(((r as u32) << 16) | ((g as u32) << 8) | b as u32)
}

pub fn primary() -> Rgba {
    if is_dark_mode() {
        rgb8(74, 174, 214)
    } else {
        rgb8(33, 137, 182)
    }
}

pub fn theme_tint() -> Rgba {
    if is_dark_mode() {
        app_bg()
    } else {
        rgb8(246, 248, 250)
    }
}

pub fn app_bg() -> Rgba {
    if is_dark_mode() {
        rgb8(24, 27, 31)
    } else {
        rgb8(246, 248, 250)
    }
}

pub fn surface() -> Rgba {
    if is_dark_mode() {
        rgb8(32, 36, 42)
    } else {
        theme_tint()
    }
}

pub fn row_bg() -> Rgba {
    if is_dark_mode() {
        rgb8(38, 43, 50)
    } else {
        rgb8(250, 252, 253)
    }
}

pub fn border() -> Rgba {
    if is_dark_mode() {
        rgb8(55, 62, 72)
    } else {
        rgb8(224, 229, 235)
    }
}

pub fn subtle_border() -> Rgba {
    if is_dark_mode() {
        rgb8(47, 54, 63)
    } else {
        rgb8(235, 239, 244)
    }
}

pub fn success() -> Rgba {
    if is_dark_mode() {
        rgb8(84, 193, 135)
    } else {
        rgb8(38, 152, 98)
    }
}

pub fn danger() -> Rgba {
    if is_dark_mode() {
        rgb8(245, 109, 120)
    } else {
        rgb8(210, 65, 82)
    }
}

pub fn muted() -> Rgba {
    if is_dark_mode() {
        rgb8(166, 176, 188)
    } else {
        rgb8(99, 111, 125)
    }
}

pub fn text_color() -> Rgba {
    if is_dark_mode() {
        rgb8(235, 239, 244)
    } else {
        rgb8(27, 34, 43)
    }
}

pub fn field_bg() -> Rgba {
    if is_dark_mode() {
        rgb8(38, 43, 50)
    } else {
        rgb8(250, 252, 253)
    }
}

pub fn widget_hover_bg() -> Rgba {
    if is_dark_mode() {
        rgb8(48, 55, 64)
    } else {
        rgb8(239, 246, 250)
    }
}

pub fn top_bar_button_bg() -> Rgba {
    if is_dark_mode() {
        rgb8(36, 41, 48)
    } else {
        rgb8(246, 248, 250)
    }
}

pub fn top_bar_hover() -> Rgba {
    if is_dark_mode() {
        rgb8(48, 55, 64)
    } else {
        rgb8(235, 241, 246)
    }
}

pub fn chip_bg(color: Rgba) -> Rgba {
    let alpha = if is_dark_mode() {
        42.0 / 255.0
    } else {
        24.0 / 255.0
    };
    Rgba { a: alpha, ..color }
}

/// The filled part of a progress bar: strong enough to read as progress, light
/// enough that the message printed over it stays legible.
pub fn progress_fill() -> Rgba {
    let alpha = if is_dark_mode() { 0.55 } else { 0.40 };
    Rgba {
        a: alpha,
        ..primary()
    }
}

pub fn white() -> Rgba {
    rgb(0xffffff)
}
