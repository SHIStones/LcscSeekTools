//! Turns the SVG documents of the LCEDA preview dialog into the drawings the
//! app displays.
//!
//! The online viewer receives a plain drawing from the product endpoint, drops
//! its background rectangle, and paints the drawing over a grid inside a square
//! viewport; zooming replaces the `viewBox`, which is why the +/− buttons step
//! the visible square by 1.2 each time. This module keeps the same recipe: the
//! template remembers the drawing without its background, every view rebuilds
//! the document with the grid and the requested window, and a fixed-size
//! `width`/`height` lets GPUI rasterize the result at twice the panel size.

use crate::lceda::{PREVIEW_FOOTPRINT_DOC_TYPE, PREVIEW_SYMBOL_DOC_TYPE};
use roxmltree::Document;

/// The logical size of one preview panel, in pixels.
pub const PANEL_PX: f32 = 300.0;

/// Drawings are rasterized with a margin around the panel so that dragging can
/// move the already-painted picture immediately, before the sharp re-render.
pub const OVERSCAN: f32 = 1.3;

const GRID_PATTERN_ID: &str = "seex-preview-grid";
const MIN_ZOOM: f32 = 0.5;
const MAX_ZOOM: f32 = 8.0;

/// The online viewer frames the symbol with a square of about 0.88 of its
/// longer side (the C2766246 symbol is 1395.5 units high and its viewBox is
/// 1200 units), and the footprint with about 1.17 of its longer side
/// (384.375 / 327.5). The same factors keep our first view close to it.
const SYMBOL_VIEW_FACTOR: f32 = 0.88;
const FOOTPRINT_VIEW_FACTOR: f32 = 1.17;

/// A rectangle in the drawing's own user units.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct DocRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl DocRect {
    pub fn center(&self) -> (f32, f32) {
        (self.x + self.width / 2.0, self.y + self.height / 2.0)
    }

    pub fn max_dim(&self) -> f32 {
        self.width.max(self.height)
    }
}

/// One clickable pin in the symbol or pad in the footprint.
#[derive(Clone, Debug, PartialEq)]
pub struct PinPart {
    /// The pin number shared by the symbol pin and the footprint pad.
    pub number: String,
    /// Axis-aligned bounds in the drawing's own units.
    pub bounds: DocRect,
}

/// The pins of one drawing plus the framing needed to map a pointer position
/// back into drawing units.
#[derive(Clone, Debug, Default)]
pub struct PartIndex {
    pub base_side: f32,
    pub view_box: DocRect,
    pub parts: Vec<PinPart>,
}

/// Where the user has moved the drawing: `zoom` multiplies the initial view,
/// `pan_x`/`pan_y` are the drag distance in panel pixels.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PanelView {
    pub zoom: f32,
    pub pan_x: f32,
    pub pan_y: f32,
}

impl PanelView {
    /// The view the panel starts at: the drawing fitted the way the online
    /// viewer frames it.
    pub fn fitted() -> Self {
        Self {
            zoom: 1.0,
            ..Self::default()
        }
    }

    pub fn zoom_by(mut self, factor: f32) -> Self {
        self.zoom = (self.zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
        self
    }
}

/// One drawing, prepared for repeated rendering.
#[derive(Debug, Clone)]
pub struct SvgTemplate {
    doc_type: u8,
    view_box: DocRect,
    /// Everything before the background rectangle.
    prefix: String,
    /// Everything after it; the rectangle itself is dropped.
    suffix: String,
    /// Pins/pads parsed from the same document, for hover highlighting.
    parts: Vec<PinPart>,
}

impl SvgTemplate {
    pub fn parse(svg: &str, doc_type: u8) -> Result<Self, String> {
        let start = svg
            .find("<svg")
            .ok_or_else(|| "the drawing has no <svg> root".to_string())?;
        let open_end = tag_end(svg, start)
            .ok_or_else(|| "the drawing has an unterminated <svg> root".to_string())?;
        let root = &svg[start..=open_end];
        let close = svg
            .rfind("</svg>")
            .ok_or_else(|| "the drawing has no </svg>".to_string())?;
        if close < open_end {
            return Err("the drawing has a malformed </svg>".to_string());
        }

        let inner = &svg[open_end + 1..close];
        let view_box =
            view_box_of(root).ok_or_else(|| "the drawing has no usable viewBox".to_string())?;
        if view_box.width <= 0.0 || view_box.height <= 0.0 {
            return Err("the drawing has an empty viewBox".to_string());
        }

        let (prefix, suffix) = split_background(inner, view_box);
        // The online page styles the footprint's pin-number texts from its own
        // CSS (white, 1 user unit). The raw SVG has no fill/size of its own, so
        // without inlining those two styles the numbers render black on black.
        let (prefix, suffix) = if doc_type == PREVIEW_FOOTPRINT_DOC_TYPE {
            (style_pin_numbers(prefix), style_pin_numbers(suffix))
        } else {
            (prefix, suffix)
        };
        Ok(Self {
            doc_type,
            view_box,
            prefix,
            suffix,
            parts: interactive_parts(svg, doc_type, view_box),
        })
    }

    pub fn view_box(&self) -> DocRect {
        self.view_box
    }

    pub fn doc_type(&self) -> u8 {
        self.doc_type
    }

    /// The pins/pads of this drawing, ready for pointer hit-testing.
    pub fn part_index(&self) -> PartIndex {
        PartIndex {
            base_side: self.view_box.max_dim() * view_factor(self.doc_type),
            view_box: self.view_box,
            parts: self.parts.clone(),
        }
    }

    /// The square window the current view shows, in drawing units. `render_px`
    /// is the width of the rasterized image; passing more than [`PANEL_PX`]
    /// widens the window by the same ratio, adding a margin around the panel.
    pub fn window(&self, view: PanelView, render_px: f32) -> DocRect {
        let zoom = view.zoom.clamp(MIN_ZOOM, MAX_ZOOM);
        let render_px = render_px.max(1.0);
        let side = (self.view_box.max_dim() * view_factor(self.doc_type) / zoom
            * (render_px / PANEL_PX))
            .max(0.5);
        let (center_x, center_y) = self.view_box.center();
        let per_px = side / render_px;
        DocRect {
            x: center_x - view.pan_x * per_px - side / 2.0,
            y: center_y - view.pan_y * per_px - side / 2.0,
            width: side,
            height: side,
        }
    }

    /// Builds a complete SVG document for one view.
    pub fn build(&self, view: PanelView, panel_px: f32) -> String {
        let window = self.window(view, panel_px);
        let (cell, stroke) = grid_for(self.doc_type);
        let mut out = String::with_capacity(self.prefix.len() + self.suffix.len() + 768);

        out.push_str("<svg xmlns=\"http://www.w3.org/2000/svg\" xmlns:xlink=\"http://www.w3.org/1999/xlink\" xmlns:c=\"https://easyeda.com/\"");
        let _ = std::fmt::Write::write_fmt(
            &mut out,
            format_args!(
                " width=\"{panel_px}\" height=\"{panel_px}\" viewBox=\"{} {} {} {}\" preserveAspectRatio=\"xMidYMid meet\"",
                window.x, window.y, window.width, window.height
            ),
        );
        out.push('>');
        let _ = std::fmt::Write::write_fmt(
            &mut out,
            format_args!(
                "<defs><pattern id=\"{GRID_PATTERN_ID}\" x=\"0\" y=\"0\" width=\"{cell}\" height=\"{cell}\" patternUnits=\"userSpaceOnUse\"><path d=\"M{cell} 0V{cell}H0\" fill=\"none\" stroke=\"#CCCCCC\" stroke-width=\"{stroke}\" stroke-opacity=\".8\"/></pattern></defs>",
            ),
        );
        let _ = std::fmt::Write::write_fmt(
            &mut out,
            format_args!(
                "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"url(#{GRID_PATTERN_ID})\" fill-opacity=\"0.8\" shape-rendering=\"crispEdges\"/>",
                window.x, window.y, window.width, window.height
            ),
        );
        out.push_str(&self.prefix);
        out.push_str(&self.suffix);
        if self.doc_type == PREVIEW_FOOTPRINT_DOC_TYPE {
            // The online viewer adds these numbers from the pad data; the raw
            // SVG has no pin-number labels of its own. Recreate them on top of
            // the pads, with the same white 1-user-unit style.
            for part in &self.parts {
                let center_x = part.bounds.x + part.bounds.width / 2.0;
                let center_y = part.bounds.y + part.bounds.height / 2.0;
                let _ = std::fmt::Write::write_fmt(
                    &mut out,
                    format_args!(
                        "<text x=\"{center_x}\" y=\"{center_y}\" dy=\"0.35em\" font-family=\"Verdana\" font-size=\"1\" fill=\"#FFFFFF\" text-anchor=\"middle\">{}</text>",
                        escape_xml(&part.number)
                    ),
                );
            }
        }
        out.push_str("</svg>");
        out
    }
}

/// Reads the pin/pad groups the online viewer uses for its hover highlight.
/// The drawing itself is still rendered from the original SVG; this is only a
/// light-weight hit map (origin + approximate bounds), not a second renderer.
fn interactive_parts(svg: &str, doc_type: u8, view_box: DocRect) -> Vec<PinPart> {
    let Ok(document) = Document::parse(svg) else {
        return Vec::new();
    };

    let mut parts = Vec::new();
    for node in document.descendants() {
        if !node.is_element() || !node.has_tag_name("g") {
            continue;
        }
        match (doc_type, node.attribute("c_partid")) {
            (PREVIEW_SYMBOL_DOC_TYPE, Some("part_pin")) => {
                let Some(number) = node
                    .attribute("c_spicepin")
                    .filter(|value| !value.is_empty())
                else {
                    continue;
                };
                let Some(origin) = node.attribute("c_origin").and_then(parse_pair) else {
                    continue;
                };
                parts.push(PinPart {
                    number: number.to_string(),
                    bounds: pin_bounds(origin, view_box),
                });
            }
            (PREVIEW_FOOTPRINT_DOC_TYPE, Some("part_pad")) => {
                let Some(number) = node.attribute("number").filter(|value| !value.is_empty())
                else {
                    continue;
                };
                let Some(origin) = node.attribute("c_origin").and_then(parse_pair) else {
                    continue;
                };
                let width = node
                    .attribute("c_width")
                    .and_then(parse_number)
                    .unwrap_or(0.0);
                let height = node
                    .attribute("c_height")
                    .and_then(parse_number)
                    .unwrap_or(0.0);
                if width <= 0.0 || height <= 0.0 {
                    continue;
                }
                let rotation = node
                    .attribute("c_rotation")
                    .and_then(parse_number)
                    .unwrap_or(0.0)
                    .to_radians();
                let (sin, cos) = rotation.sin_cos();
                let half_x = (width / 2.0) * cos.abs() + (height / 2.0) * sin.abs();
                let half_y = (width / 2.0) * sin.abs() + (height / 2.0) * cos.abs();
                parts.push(PinPart {
                    number: number.to_string(),
                    bounds: DocRect {
                        x: origin.0 - half_x,
                        y: origin.1 - half_y,
                        width: half_x * 2.0,
                        height: half_y * 2.0,
                    },
                });
            }
            _ => {}
        }
    }

    // The symbol also carries its visible pin numbers as <text> nodes. They
    // give a reliable hover target even when the editor's local pin origin is
    // wrapped by a different transform than the drawing itself.
    if doc_type == PREVIEW_SYMBOL_DOC_TYPE {
        for node in document
            .descendants()
            .filter(|node| node.has_tag_name("text"))
        {
            let Some(label) = node.text().map(str::trim) else {
                continue;
            };
            if label.is_empty() || !label.bytes().all(|byte| byte.is_ascii_digit()) {
                continue;
            }
            let Some(x) = node.attribute("x").and_then(parse_number) else {
                continue;
            };
            let Some(y) = node.attribute("y").and_then(parse_number) else {
                continue;
            };
            if x < view_box.x
                || x > view_box.x + view_box.width
                || y < view_box.y
                || y > view_box.y + view_box.height
            {
                continue;
            }
            parts.push(PinPart {
                number: label.to_string(),
                bounds: DocRect {
                    x: x - 6.0,
                    y: y - 6.0,
                    width: 12.0,
                    height: 12.0,
                },
            });
        }
    }

    parts
}

/// A pin is a short line growing from its connection point towards the body;
/// this box is intentionally a little generous so hovering is forgiving.
fn pin_bounds(origin: (f32, f32), view_box: DocRect) -> DocRect {
    let (center_x, center_y) = view_box.center();
    let length = view_box.max_dim() * 0.016;
    let thickness = view_box.max_dim() * 0.004;
    let horizontal = (origin.0 - center_x).abs() > view_box.width * 0.25;

    if horizontal {
        let (x0, x1) = if origin.0 < center_x {
            (origin.0 - thickness, origin.0 + length)
        } else {
            (origin.0 - length, origin.0 + thickness)
        };
        DocRect {
            x: x0,
            y: origin.1 - thickness,
            width: x1 - x0,
            height: thickness * 2.0,
        }
    } else {
        let (y0, y1) = if origin.1 < center_y {
            (origin.1 - thickness, origin.1 + length)
        } else {
            (origin.1 - length, origin.1 + thickness)
        };
        DocRect {
            x: origin.0 - thickness,
            y: y0,
            width: thickness * 2.0,
            height: y1 - y0,
        }
    }
}

fn style_pin_numbers(markup: String) -> String {
    markup.replace(
        "<text id=\"textTemp\"",
        "<text id=\"textTemp\" fill=\"#FFFFFF\" font-size=\"1\" font-family=\"Verdana\"",
    )
}

fn escape_xml(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn parse_pair(value: &str) -> Option<(f32, f32)> {
    let mut numbers = value
        .split(|character: char| character == ',' || character.is_whitespace())
        .filter(|part| !part.is_empty());
    let x = numbers.next()?.parse().ok()?;
    let y = numbers.next()?.parse().ok()?;
    Some((x, y))
}

fn view_factor(doc_type: u8) -> f32 {
    if doc_type == PREVIEW_SYMBOL_DOC_TYPE {
        SYMBOL_VIEW_FACTOR
    } else if doc_type == PREVIEW_FOOTPRINT_DOC_TYPE {
        FOOTPRINT_VIEW_FACTOR
    } else {
        1.08
    }
}

/// The grid the online viewer injects: a 20-unit cell with a 4-unit stroke for
/// symbols and a 10-unit cell with a 1.28-unit stroke for footprints.
fn grid_for(doc_type: u8) -> (f32, f32) {
    if doc_type == PREVIEW_SYMBOL_DOC_TYPE {
        (20.0, 4.0)
    } else if doc_type == PREVIEW_FOOTPRINT_DOC_TYPE {
        (10.0, 1.28125)
    } else {
        (10.0, 1.0)
    }
}

/// Finds the `>` that closes the tag starting at `start`, ignoring `>` inside
/// quoted attribute values.
fn tag_end(text: &str, start: usize) -> Option<usize> {
    let mut quote = None;
    for (offset, character) in text[start..].char_indices() {
        match quote {
            Some(active) => {
                if character == active {
                    quote = None;
                }
            }
            None => match character {
                '"' | '\'' => quote = Some(character),
                '>' => return Some(start + offset),
                _ => {}
            },
        }
    }
    None
}

/// Reads one attribute from an opening tag.
fn attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let bytes = tag.as_bytes();
    let mut search = 0usize;
    while search < bytes.len() {
        let relative = tag[search..].find(name)?;
        let index = search + relative;
        let before_ok = index == 0
            || (!bytes[index - 1].is_ascii_alphanumeric()
                && bytes[index - 1] != b'-'
                && bytes[index - 1] != b'_');
        let after = index + name.len();
        let after_ok =
            after < bytes.len() && (bytes[after].is_ascii_whitespace() || bytes[after] == b'=');
        if before_ok && after_ok {
            let mut cursor = after;
            while cursor < bytes.len() && bytes[cursor].is_ascii_whitespace() {
                cursor += 1;
            }
            if cursor < bytes.len() && bytes[cursor] == b'=' {
                cursor += 1;
                while cursor < bytes.len() && bytes[cursor].is_ascii_whitespace() {
                    cursor += 1;
                }
                if cursor < bytes.len() && (bytes[cursor] == b'"' || bytes[cursor] == b'\'') {
                    let quote = bytes[cursor] as char;
                    let value_start = cursor + 1;
                    if let Some(relative_end) = tag[value_start..].find(quote) {
                        return Some(&tag[value_start..value_start + relative_end]);
                    }
                }
            }
        }
        search = index + name.len();
    }
    None
}

fn view_box_of(root: &str) -> Option<DocRect> {
    if let Some(value) = attr(root, "viewBox") {
        let numbers = value
            .split(|character: char| character.is_whitespace() || character == ',')
            .filter(|part| !part.is_empty())
            .filter_map(|part| part.parse::<f32>().ok())
            .collect::<Vec<_>>();
        if numbers.len() == 4 && numbers.iter().all(|number| number.is_finite()) {
            return Some(DocRect {
                x: numbers[0],
                y: numbers[1],
                width: numbers[2],
                height: numbers[3],
            });
        }
    }

    let width = attr(root, "width").and_then(parse_length)?;
    let height = attr(root, "height").and_then(parse_length)?;
    if width <= 0.0 || height <= 0.0 {
        return None;
    }
    Some(DocRect {
        x: 0.0,
        y: 0.0,
        width,
        height,
    })
}

/// Splits the drawing at the full-canvas background rectangle, which is
/// replaced by the grid.
fn split_background(inner: &str, view_box: DocRect) -> (String, String) {
    let mut cursor = 0usize;
    while let Some(relative) = inner[cursor..].find("<rect") {
        let start = cursor + relative;
        let Some(end) = tag_end(inner, start) else {
            break;
        };
        let tag = &inner[start..=end];
        if is_full_bleed_rect(tag, view_box) {
            let closing = !tag.trim_end().ends_with("/>");
            let after = if closing {
                inner[end + 1..]
                    .find("</rect>")
                    .map(|relative| end + 1 + relative + "</rect>".len())
                    .unwrap_or(end + 1)
            } else {
                end + 1
            };
            return (inner[..start].to_string(), inner[after..].to_string());
        }
        cursor = end + 1;
    }
    (inner.to_string(), String::new())
}

fn is_full_bleed_rect(tag: &str, view_box: DocRect) -> bool {
    let Some(x) = attr(tag, "x").and_then(parse_number) else {
        return false;
    };
    let Some(y) = attr(tag, "y").and_then(parse_number) else {
        return false;
    };
    let Some(width) = attr(tag, "width").and_then(parse_number) else {
        return false;
    };
    let Some(height) = attr(tag, "height").and_then(parse_number) else {
        return false;
    };

    (x - view_box.x).abs() <= 0.5
        && (y - view_box.y).abs() <= 0.5
        && (width - view_box.width).abs() <= 0.5
        && (height - view_box.height).abs() <= 0.5
}

fn parse_number(value: &str) -> Option<f32> {
    value.trim().parse::<f32>().ok()
}

fn parse_length(value: &str) -> Option<f32> {
    let value = value.trim();
    let (number, scale) = if let Some(number) = value.strip_suffix("mm") {
        (number, 3.779_527_6)
    } else if let Some(number) = value.strip_suffix("cm") {
        (number, 37.795_277)
    } else if let Some(number) = value.strip_suffix("in") {
        (number, 96.0)
    } else if let Some(number) = value.strip_suffix("pt") {
        (number, 4.0 / 3.0)
    } else if let Some(number) = value.strip_suffix("pc") {
        (number, 16.0)
    } else {
        (value.strip_suffix("px").unwrap_or(value), 1.0)
    };
    parse_number(number).map(|number| number * scale)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SYMBOL: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="125.5" height="1395.5" viewBox="337.2 -12.8 125.5 1395.5"><title>pins</title><rect x="337.2" y="-12.8" width="125.5" height="1395.5" fill="#FFFFFF" stroke="none"/><g id="content"><path d="M 0 0 L 10 10"/></g></svg>"##;

    const FOOTPRINT: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="83.185mm" height="31.42mm" viewBox="3894 2906 327.5 123.7"><rect x="3894" y="2906" width="327.5" height="123.7" fill="#000000"/><style>*[layerid="1"] {fill:#FF0000;}</style><polygon layerid="1" points="0,0 1,0 1,1"/></svg>"##;

    #[test]
    fn drops_the_full_canvas_background_and_keeps_the_drawing() {
        let template = SvgTemplate::parse(SYMBOL, PREVIEW_SYMBOL_DOC_TYPE).expect("parse symbol");
        let built = template.build(PanelView::fitted(), PANEL_PX);

        assert!(!built.contains("fill=\"#FFFFFF\""));
        assert!(built.contains("id=\"content\""));
        assert!(built.contains("M 0 0 L 10 10"));
        assert!(built.contains(GRID_PATTERN_ID));
        assert!(built.contains("width=\"300\""));
    }

    #[test]
    fn frames_the_symbol_like_the_online_viewer() {
        let template = SvgTemplate::parse(SYMBOL, PREVIEW_SYMBOL_DOC_TYPE).expect("parse symbol");
        let window = template.window(PanelView::fitted(), PANEL_PX);

        // 1395.5 * 0.88, centred on the drawing's own centre.
        assert!((window.width - 1228.04).abs() < 0.05, "{window:?}");
        assert!((window.x - (399.95 - 614.02)).abs() < 0.05, "{window:?}");
        assert!((window.y - (684.95 - 614.02)).abs() < 0.05, "{window:?}");
    }

    #[test]
    fn frames_the_footprint_like_the_online_viewer() {
        let template =
            SvgTemplate::parse(FOOTPRINT, PREVIEW_FOOTPRINT_DOC_TYPE).expect("parse footprint");
        let window = template.window(PanelView::fitted(), PANEL_PX);

        // 327.5 * 1.17.
        assert!((window.width - 383.175).abs() < 0.05, "{window:?}");
    }

    #[test]
    fn widens_the_window_for_the_dragging_margin() {
        let template = SvgTemplate::parse(SYMBOL, PREVIEW_SYMBOL_DOC_TYPE).expect("parse symbol");
        let fitted = template.window(PanelView::fitted(), PANEL_PX);
        let wide = template.window(PanelView::fitted(), PANEL_PX * OVERSCAN);

        assert!((wide.width - fitted.width * OVERSCAN).abs() < 0.01);
        assert!((wide.center().0 - fitted.center().0).abs() < 0.01);
        assert!((wide.center().1 - fitted.center().1).abs() < 0.01);
    }

    #[test]
    fn indexes_pins_and_pads_for_hovering() {
        const PINS: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100"><g c_partid="part_pin" c_spicepin="1" c_origin="2,50"><path d="M 2 50 h 20"/></g><g c_partid="part_pin" c_spicepin="2" c_origin="98,50"><path d="M 98 50 h -20"/></g></svg>"##;
        let template = SvgTemplate::parse(PINS, PREVIEW_SYMBOL_DOC_TYPE).expect("parse pins");
        let index = template.part_index();
        assert_eq!(index.parts.len(), 2);
        assert_eq!(index.parts[0].number, "1");
        assert_eq!(index.parts[1].number, "2");
        assert!(index.parts[0].bounds.width > 1.0);

        const PADS: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100"><g c_partid="part_pad" number="1" c_origin="50,50" c_width="2" c_height="8" c_rotation="0"><polygon points="49,46 51,46 51,54 49,54"/></g><text id="textTemp" x="50" y="50">1</text></svg>"##;
        let template = SvgTemplate::parse(PADS, PREVIEW_FOOTPRINT_DOC_TYPE).expect("parse pads");
        let index = template.part_index();
        assert_eq!(index.parts.len(), 1);
        let part = &index.parts[0];
        assert_eq!(part.number, "1");
        assert!((part.bounds.x - 49.0).abs() < 0.01);
        assert!((part.bounds.y - 46.0).abs() < 0.01);
        assert!((part.bounds.width - 2.0).abs() < 0.01);
        assert!((part.bounds.height - 8.0).abs() < 0.01);
        let built = template.build(PanelView::fitted(), PANEL_PX);
        assert!(built.contains("fill=\"#FFFFFF\" font-size=\"1\" font-family=\"Verdana\""));
        assert!(built.contains(">1</text>"));
    }

    #[test]
    fn zoom_and_pan_move_the_window() {
        let template = SvgTemplate::parse(SYMBOL, PREVIEW_SYMBOL_DOC_TYPE).expect("parse symbol");
        let fitted = template.window(PanelView::fitted(), PANEL_PX);
        let zoomed = template.window(
            PanelView {
                zoom: 2.0,
                ..PanelView::fitted()
            },
            PANEL_PX,
        );
        assert!((zoomed.width - fitted.width / 2.0).abs() < 0.01);

        let panned = template.window(
            PanelView {
                pan_x: 30.0,
                ..PanelView::fitted()
            },
            PANEL_PX,
        );
        let per_px = fitted.width / PANEL_PX;
        assert!((panned.x - (fitted.x - 30.0 * per_px)).abs() < 0.01);
    }

    #[test]
    fn reads_single_quoted_view_boxes_and_falls_back_to_sizes() {
        let value = r#"<svg viewBox='0 0 10 20'><rect x='0' y='0' width='10' height='20'/></svg>"#;
        let template = SvgTemplate::parse(value, PREVIEW_SYMBOL_DOC_TYPE).expect("parse");
        assert_eq!(
            template.view_box(),
            DocRect {
                x: 0.0,
                y: 0.0,
                width: 10.0,
                height: 20.0
            }
        );

        let sized = r#"<svg width="100mm" height="50mm"><rect x="0" y="0" width="377.95276" height="188.97638"/></svg>"#;
        let template = SvgTemplate::parse(sized, PREVIEW_FOOTPRINT_DOC_TYPE).expect("parse sizes");
        assert!((template.view_box().width - 377.952_76).abs() < 0.01);
    }

    #[test]
    fn rejects_a_document_without_a_root() {
        assert!(SvgTemplate::parse("<div></div>", PREVIEW_SYMBOL_DOC_TYPE).is_err());
    }
}
