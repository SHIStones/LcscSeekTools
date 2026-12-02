//! The collapsed desktop widget, drawn by hand into a per-pixel-alpha bitmap.
//!
//! Snow Shot's floating toolbar avoids the wide rectangular DWM shadow because
//! its whole window is one `WA_TranslucentBackground` surface: Qt paints the
//! card *and* its light shadow into that bitmap, so the window manager only
//! sees alpha, never an opaque rectangle.
//!
//! A WebView2 child window cannot be part of such a bitmap, and making its
//! host layered with LWA_COLORKEY destroys the WebView's mouse input. So the
//! collapsed widget gets a window of its own with no child windows at all:
//! `UpdateLayeredWindow` supplies the pixels, and the expanded input field is
//! a separate ordinary window that is only shown while the user is typing.

/// Signed distance to a rounded rectangle centred at `(cx, cy)`.
fn rounded_rect(px: f32, py: f32, cx: f32, cy: f32, half: f32, r: f32) -> f32 {
    let qx = (px - cx).abs() - (half - r);
    let qy = (py - cy).abs() - (half - r);
    qx.max(qy).min(0.0) + (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() - r
}

/// Distance from a point to a line segment.
fn segment(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let pax = px - ax;
    let pay = py - ay;
    let bax = bx - ax;
    let bay = by - ay;
    let h = ((pax * bax + pay * bay) / (bax * bax + bay * bay)).clamp(0.0, 1.0);
    ((pax - bax * h).powi(2) + (pay - bay * h).powi(2)).sqrt()
}

/// One pixel of premultiplied BGRA over another. `src` is straight B, G, R.
fn over(dst: &mut [u8; 4], src: [u8; 3], alpha: f32) {
    let sa = alpha.clamp(0.0, 1.0);
    if sa <= 0.0 {
        return;
    }
    let inv = 1.0 - sa;
    for (d, s) in dst.iter_mut().take(3).zip(src.iter()) {
        *d = (*s as f32 * sa + *d as f32 * inv).round() as u8;
    }
    dst[3] = (sa * 255.0 + dst[3] as f32 * inv).round() as u8;
}

fn coverage(distance: f32) -> f32 {
    (0.5 - distance).clamp(0.0, 1.0)
}

/// Renders the card, its icon and the soft shadow. `size` is in device pixels;
/// `scale` is device pixels per CSS pixel; `card_css` is the configured card
/// edge (36/48/60) and `opacity` is 0..1. The returned buffer is premultiplied
/// BGRA, top-down, ready for `UpdateLayeredWindow`.
pub fn paint(
    size: i32,
    scale: f32,
    card_css: f32,
    opacity: f32,
    feedback: Option<bool>,
) -> Vec<u8> {
    let pad = 12.0 * scale;
    // The mark scales with the card; the shadow margin stays a fixed 12 CSS px.
    let s = scale * (card_css / 48.0);
    let radius = 12.0 * s;
    let centre = size as f32 / 2.0;
    let half = (size as f32 - 2.0 * pad) / 2.0;
    let sigma = 3.2 * scale;
    let mut out = vec![0u8; (size * size * 4) as usize];

    for y in 0..size {
        for x in 0..size {
            let px = x as f32 + 0.5;
            let py = y as f32 + 0.5;
            let mut c = [0u8; 4];

            // Shadow: a smooth, monotonic falloff around the card shape with
            // no downward offset. A hard `ds > 0` test used to make alpha jump
            // from 0 to its peak at the shadow edge, and an offset piled a dark
            // band just below the card — both read as a second bottom border.
            let ds = rounded_rect(px, py, centre, centre, half, radius);
            let a = 0.11 * 0.5 * (1.0 - (1.1 * ds / sigma).tanh());
            if a > 0.004 {
                // Black, so premultiplied RGB stays zero.
                c[3] = (a * 255.0).round() as u8;
            }

            // White card. The border is only a whisper — Snow Shot's card has
            // no visible stroke, and a stronger one reads as a second edge.
            let dc = rounded_rect(px, py, centre, centre, half, radius);
            let card = coverage(dc);
            if card > 0.0 {
                let edge = if dc > -1.2 * s {
                    [250, 250, 250]
                } else {
                    [255, 255, 255]
                };
                over(&mut c, edge, card);
            }

            // LcscSeekTools mark: dark blue ring with an orange downward arrow.
            let ring_r = 13.0 * s;
            let ring = ((px - centre).powi(2) + (py - centre).powi(2)).sqrt();
            let ring_cov = coverage((ring - ring_r).abs() - 1.3 * s);
            if ring_cov > 0.0 {
                over(&mut c, [82, 59, 22], ring_cov); // #163B52
            }
            let stroke = 1.9 * s;
            let tip = 8.0 * s;
            let mut arrow = f32::MAX;
            arrow = arrow.min(segment(px, py, centre, centre - tip, centre, centre + tip) - stroke);
            arrow = arrow.min(
                segment(
                    px,
                    py,
                    centre - 6.2 * s,
                    centre + 1.5 * s,
                    centre,
                    centre + tip,
                ) - stroke,
            );
            arrow = arrow.min(
                segment(
                    px,
                    py,
                    centre + 6.2 * s,
                    centre + 1.5 * s,
                    centre,
                    centre + tip,
                ) - stroke,
            );
            let arrow_cov = coverage(arrow);
            if arrow_cov > 0.0 {
                over(&mut c, [56, 107, 242], arrow_cov); // #F26B38
            }

            // Result dot after a quick export.
            if let Some(ok) = feedback {
                let dx = px - (centre + half - 5.0 * s);
                let dy = py - (centre - half + 5.0 * s);
                let dot_cov = coverage((dx * dx + dy * dy).sqrt() - 3.5 * s);
                if dot_cov > 0.0 {
                    let colour = if ok { [26, 196, 82] } else { [79, 77, 255] };
                    over(&mut c, colour, dot_cov);
                }
            }

            let offset = ((y * size + x) * 4) as usize;
            out[offset..offset + 4].copy_from_slice(&c);
        }
    }

    // Premultiplied BGRA scales cleanly by multiplying every channel, alpha
    // included. This is what makes the whole widget translucent without a
    // second layered-window attribute (which would break WebView2 input).
    let opacity = opacity.clamp(0.0, 1.0);
    if opacity < 1.0 {
        for pixel in out.chunks_exact_mut(4) {
            for channel in pixel.iter_mut() {
                *channel = (*channel as f32 * opacity).round() as u8;
            }
        }
    }
    out
}

#[cfg(windows)]
pub fn apply(
    hwnd: *mut core::ffi::c_void,
    size: i32,
    scale: f32,
    card_css: f32,
    opacity: f32,
    feedback: Option<bool>,
) {
    use windows_sys::Win32::Foundation::{POINT, SIZE};
    use windows_sys::Win32::Graphics::Gdi::{
        AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
        CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC,
        ReleaseDC, SelectObject,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{ULW_ALPHA, UpdateLayeredWindow};

    let pixels = paint(size, scale, card_css, opacity, feedback);
    unsafe {
        let screen = GetDC(std::ptr::null_mut());
        let mem = CreateCompatibleDC(screen);
        let mut info: BITMAPINFO = std::mem::zeroed();
        info.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size,
            // Negative height keeps the DIB top-down, matching our buffer.
            biHeight: -size,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..Default::default()
        };
        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        let bitmap = CreateDIBSection(
            mem,
            &info,
            DIB_RGB_COLORS,
            &mut bits,
            std::ptr::null_mut(),
            0,
        );
        if bitmap.is_null() || bits.is_null() {
            DeleteDC(mem);
            ReleaseDC(std::ptr::null_mut(), screen);
            return;
        }
        let old = SelectObject(mem, bitmap);
        std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits.cast::<u8>(), pixels.len());

        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let extent = SIZE { cx: size, cy: size };
        let origin = POINT { x: 0, y: 0 };
        // pptDst = NULL keeps the current window position.
        UpdateLayeredWindow(
            hwnd,
            std::ptr::null_mut(),
            std::ptr::null(),
            &extent,
            mem,
            &origin,
            0,
            &blend,
            ULW_ALPHA,
        );
        SelectObject(mem, old);
        DeleteObject(bitmap);
        DeleteDC(mem);
        ReleaseDC(std::ptr::null_mut(), screen);
    }
}

#[cfg(not(windows))]
pub fn apply(
    _hwnd: *mut core::ffi::c_void,
    _size: i32,
    _scale: f32,
    _card_css: f32,
    _opacity: f32,
    _feedback: Option<bool>,
) {
}

#[cfg(test)]
mod tests {
    use super::paint;

    fn pixel(buf: &[u8], size: i32, x: i32, y: i32) -> [u8; 4] {
        let i = ((y * size + x) * 4) as usize;
        [buf[i], buf[i + 1], buf[i + 2], buf[i + 3]]
    }

    #[test]
    fn card_is_opaque_and_margin_is_transparent() {
        let size = 108;
        let buf = paint(size, 1.5, 48.0, 1.0, None);
        assert_eq!(pixel(&buf, size, 54, 54)[3], 255, "card centre is opaque");
        assert_eq!(pixel(&buf, size, 0, 0)[3], 0, "outer corner is transparent");
        assert_eq!(pixel(&buf, size, size - 1, size - 1)[3], 0);
    }

    #[test]
    fn icon_uses_the_brand_colours() {
        let size = 108;
        let buf = paint(size, 1.5, 48.0, 1.0, None);
        let mut blue = 0;
        let mut orange = 0;
        for y in 20..88 {
            for x in 20..88 {
                let [b, g, r, a] = pixel(&buf, size, x, y);
                if a == 255 && r == 22 && g == 59 && b == 82 {
                    blue += 1;
                }
                if a == 255 && r == 242 && g == 107 && b == 56 {
                    orange += 1;
                }
            }
        }
        assert!(blue > 100, "dark blue ring: {blue}");
        assert!(orange > 80, "orange arrow: {orange}");
    }

    #[test]
    fn shadow_has_no_second_edge() {
        let size = 108;
        let buf = paint(size, 1.5, 48.0, 1.0, None);
        // Below the card's bottom edge the alpha must fall away smoothly. A
        // jump back up means a hard shadow boundary, which reads as a second
        // bottom border on the card.
        let mut previous = u8::MAX;
        for y in 88..size {
            let a = pixel(&buf, size, 54, y)[3];
            assert!(
                a <= previous.saturating_add(1),
                "shadow alpha jumps at y={y}: {previous} -> {a}"
            );
            previous = a;
        }
    }

    #[test]
    fn size_and_opacity_change_the_bitmap() {
        let size = 108;
        let medium = paint(size, 1.5, 48.0, 1.0, None);
        assert_ne!(medium, paint(size, 1.5, 36.0, 1.0, None));
        assert_ne!(medium, paint(size, 1.5, 60.0, 1.0, None));

        let faded = paint(size, 1.5, 48.0, 0.7, None);
        let full = pixel(&medium, size, 54, 54);
        let centre = pixel(&faded, size, 54, 54);
        assert_eq!(full[3], 255);
        assert!((centre[3] as i32 - 179).abs() <= 2, "alpha: {}", centre[3]);
        // Every premultiplied channel scales by the same factor.
        for (channel, value) in centre.iter().enumerate() {
            let expected = (full[channel] as f32 * 0.7).round() as i32;
            assert!(
                (*value as i32 - expected).abs() <= 1,
                "channel {channel}: {} != {expected}",
                *value
            );
        }
    }

    #[test]
    fn feedback_dot_changes_the_bitmap() {
        let size = 108;
        let plain = paint(size, 1.5, 48.0, 1.0, None);
        assert_ne!(plain, paint(size, 1.5, 48.0, 1.0, Some(true)));
        assert_ne!(plain, paint(size, 1.5, 48.0, 1.0, Some(false)));
        assert_ne!(
            paint(size, 1.5, 48.0, 1.0, Some(true)),
            paint(size, 1.5, 48.0, 1.0, Some(false))
        );
    }
}
