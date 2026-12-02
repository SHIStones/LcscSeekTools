//! The LcscSeekTools palette and font plumbing.
//!
//! The colours follow an Ant Design style token set: a neutral grey page, white
//! cards, one saturated blue for anything interactive, and a three-step text
//! ramp. Dark mode keeps the same roles but swaps in the deeper surfaces and a
//! slightly brighter blue, because `#1677FF` loses contrast on near-black.

use gpui_kit::*;
use std::sync::atomic::{AtomicBool, Ordering};

/// egui drew at 24pt for a 32px row; GPUI measures in pixels, so keep the same
/// reduction the old UI applied to every font size it asked for. The result is
/// rounded to whole pixels: a fractional size rasterises with blurry stems.
pub const FONT_SCALE_FROM_CURRENT: f32 = 0.75;

static DARK_MODE: AtomicBool = AtomicBool::new(false);

/// Corner radii. Controls take the small one, cards the large one, and the
/// floating toolbar the extra-large one so it reads as a separate object.
pub const RADIUS_SM: f32 = 6.0;
pub const RADIUS_MD: f32 = 8.0;
pub const RADIUS_LG: f32 = 10.0;
pub const RADIUS_XL: f32 = 12.0;

/// Control heights. 32px is the default; primary actions get 36px.
pub const CONTROL_H: f32 = 32.0;
pub const CONTROL_H_LG: f32 = 36.0;

/// The type ramp, in logical pixels.
pub const FONT_TITLE: f32 = 22.0;
pub const FONT_CARD_TITLE: f32 = 14.0;
pub const FONT_BODY: f32 = 14.0;
pub const FONT_LABEL: f32 = 13.0;
pub const FONT_SMALL: f32 = 12.0;
pub const FONT_GROUP: f32 = 12.0;

/// The 4px spacing scale.
pub const SPACE_1: f32 = 4.0;
pub const SPACE_2: f32 = 8.0;
pub const SPACE_3: f32 = 12.0;
pub const SPACE_4: f32 = 16.0;
pub const SPACE_6: f32 = 24.0;
pub const SPACE_8: f32 = 32.0;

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

fn rgba8(r: u8, g: u8, b: u8, a: f32) -> Rgba {
    Rgba { a, ..rgb8(r, g, b) }
}

// ---------------------------------------------------------------- surfaces

/// The page behind every card.
pub fn app_bg() -> Rgba {
    if is_dark_mode() {
        rgb8(0x00, 0x00, 0x00)
    } else {
        rgb8(0xF5, 0xF5, 0xF5)
    }
}

/// A card, an input, or the title bar.
pub fn surface() -> Rgba {
    if is_dark_mode() {
        rgb8(0x14, 0x14, 0x14)
    } else {
        rgb8(0xFF, 0xFF, 0xFF)
    }
}

/// The navigation rail. Dark mode keeps Ant Design's deep navy, which reads as
/// a distinctly separate surface rather than another grey panel.
pub fn sider() -> Rgba {
    if is_dark_mode() {
        rgb8(0x00, 0x15, 0x29)
    } else {
        rgb8(0xFF, 0xFF, 0xFF)
    }
}

/// Neutral fill: segmented tracks, progress slots, tag backgrounds.
pub fn fill() -> Rgba {
    if is_dark_mode() {
        rgb8(0x26, 0x26, 0x26)
    } else {
        rgb8(0xF0, 0xF0, 0xF0)
    }
}

/// The faintest surface step, used for card headers and table heads.
pub fn surface_alt() -> Rgba {
    if is_dark_mode() {
        rgb8(0x1A, 0x1A, 0x1A)
    } else {
        rgb8(0xFA, 0xFA, 0xFA)
    }
}

/// Backwards-compatible alias for the old name.
pub fn theme_tint() -> Rgba {
    surface_alt()
}

/// A table or list row at rest.
pub fn row_bg() -> Rgba {
    surface()
}

/// An input box at rest.
pub fn field_bg() -> Rgba {
    surface()
}

// ---------------------------------------------------------------- accents

pub fn primary() -> Rgba {
    if is_dark_mode() {
        rgb8(0x40, 0x96, 0xFF)
    } else {
        rgb8(0x16, 0x77, 0xFF)
    }
}

pub fn primary_hover() -> Rgba {
    if is_dark_mode() {
        rgb8(0x69, 0xB1, 0xFF)
    } else {
        rgb8(0x40, 0x96, 0xFF)
    }
}

pub fn primary_active() -> Rgba {
    if is_dark_mode() {
        rgb8(0x16, 0x77, 0xFF)
    } else {
        rgb8(0x09, 0x58, 0xD9)
    }
}

/// The tint behind a selected row, an active nav item, or an info badge.
pub fn primary_bg() -> Rgba {
    if is_dark_mode() {
        rgba8(0x40, 0x96, 0xFF, 0.16)
    } else {
        rgb8(0xE6, 0xF4, 0xFF)
    }
}

pub fn purple() -> Rgba {
    if is_dark_mode() {
        rgb8(0xB3, 0x7F, 0xEB)
    } else {
        rgb8(0x92, 0x54, 0xDE)
    }
}

pub fn green() -> Rgba {
    if is_dark_mode() {
        rgb8(0x95, 0xDE, 0x64)
    } else {
        rgb8(0x81, 0xD5, 0x50)
    }
}

// ---------------------------------------------------------------- status

pub fn success() -> Rgba {
    if is_dark_mode() {
        rgb8(0x73, 0xD1, 0x3D)
    } else {
        rgb8(0x52, 0xC4, 0x1A)
    }
}

pub fn warning() -> Rgba {
    if is_dark_mode() {
        rgb8(0xFF, 0xC5, 0x3D)
    } else {
        rgb8(0xFA, 0xAD, 0x14)
    }
}

pub fn danger() -> Rgba {
    if is_dark_mode() {
        rgb8(0xFF, 0x78, 0x75)
    } else {
        rgb8(0xFF, 0x4D, 0x4F)
    }
}

// ---------------------------------------------------------------- text

pub fn text_color() -> Rgba {
    if is_dark_mode() {
        rgb8(0xE6, 0xE6, 0xE6)
    } else {
        rgb8(0x1F, 0x1F, 0x1F)
    }
}

pub fn text_secondary() -> Rgba {
    if is_dark_mode() {
        rgb8(0xA6, 0xA6, 0xA6)
    } else {
        rgb8(0x59, 0x59, 0x59)
    }
}

pub fn text_tertiary() -> Rgba {
    if is_dark_mode() {
        rgb8(0x73, 0x73, 0x73)
    } else {
        rgb8(0x8C, 0x8C, 0x8C)
    }
}

/// The old name for the description-text role.
pub fn muted() -> Rgba {
    text_tertiary()
}

// ---------------------------------------------------------------- lines

pub fn border() -> Rgba {
    if is_dark_mode() {
        rgb8(0x42, 0x42, 0x42)
    } else {
        rgb8(0xD9, 0xD9, 0xD9)
    }
}

pub fn subtle_border() -> Rgba {
    if is_dark_mode() {
        rgb8(0x2A, 0x2A, 0x2A)
    } else {
        rgb8(0xF0, 0xF0, 0xF0)
    }
}

/// The hairline between the rail and the page.
pub fn sider_border() -> Rgba {
    if is_dark_mode() {
        rgb8(0x0B, 0x22, 0x39)
    } else {
        rgb8(0xF0, 0xF0, 0xF0)
    }
}

// ---------------------------------------------------------------- widgets

pub fn widget_hover_bg() -> Rgba {
    if is_dark_mode() {
        rgb8(0x1F, 0x1F, 0x1F)
    } else {
        rgb8(0xFA, 0xFA, 0xFA)
    }
}

/// A nav item or icon button under the pointer.
pub fn nav_hover_bg() -> Rgba {
    if is_dark_mode() {
        rgba8(0xFF, 0xFF, 0xFF, 0.06)
    } else {
        rgb8(0xF0, 0xF0, 0xF0)
    }
}

/// The nav rail's own text, which sits on navy in dark mode.
pub fn nav_text() -> Rgba {
    if is_dark_mode() {
        rgb8(0xA6, 0xB4, 0xC2)
    } else {
        text_secondary()
    }
}

pub fn nav_text_active() -> Rgba {
    if is_dark_mode() {
        rgb8(0x69, 0xB1, 0xFF)
    } else {
        primary()
    }
}

pub fn top_bar_button_bg() -> Rgba {
    surface()
}

pub fn top_bar_hover() -> Rgba {
    nav_hover_bg()
}

pub fn chip_bg(color: Rgba) -> Rgba {
    let alpha = if is_dark_mode() { 0.18 } else { 0.10 };
    Rgba { a: alpha, ..color }
}

/// The filled part of a progress bar.
pub fn progress_fill() -> Rgba {
    primary()
}

pub fn white() -> Rgba {
    rgb(0xffffff)
}

/// The shadow under a card. One step only: the design keeps elevation quiet.
pub fn card_shadow() -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: if is_dark_mode() {
            rgba8(0x00, 0x00, 0x00, 0.5).into()
        } else {
            rgba8(0x00, 0x00, 0x00, 0.04).into()
        },
        offset: point(px(0.0), px(1.0)),
        blur_radius: px(2.0),
        spread_radius: px(0.0),
        inset: false,
    }]
}

/// The shadow under the floating toolbar and the toast.
pub fn overlay_shadow() -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: if is_dark_mode() {
            rgba8(0x00, 0x00, 0x00, 0.6).into()
        } else {
            rgba8(0x00, 0x00, 0x00, 0.12).into()
        },
        offset: point(px(0.0), px(6.0)),
        blur_radius: px(24.0),
        spread_radius: px(0.0),
        inset: false,
    }]
}
