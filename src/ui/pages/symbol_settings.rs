//! The Symbol Settings page: how every Altium SchLib symbol is drawn.
//!
//! The preview is a small inline SVG so the zig-zag body and the locating dot
//! read exactly as they will in Altium. Every change is saved automatically and
//! picked up by the next export.

use gpui_kit::*;

use crate::config::{LineWidth, MILS_PER_SYMBOL_UNIT, ResistorStyle, SymbolConfig};
use crate::ui::app::LcscSeekToolsUi;
use crate::ui::{components, locale, theme};

/// A small, deliberate palette: the colours Altium symbols normally use, plus
/// a few accents. RGB triples are what the config stores.
const PALETTE: [[u8; 3]; 10] = [
    [0, 0, 0],
    [89, 89, 89],
    [166, 166, 166],
    [255, 255, 255],
    [178, 34, 34],
    [0, 128, 0],
    [0, 0, 200],
    [255, 140, 0],
    [128, 0, 128],
    [255, 255, 224],
];

type ColorSetter = fn(&mut SymbolConfig, [u8; 3]);

fn hex(color: [u8; 3]) -> String {
    format!("#{:02X}{:02X}{:02X}", color[0], color[1], color[2])
}

fn rgba(color: [u8; 3]) -> Rgba {
    rgb(((color[0] as u32) << 16) | ((color[1] as u32) << 8) | color[2] as u32)
}

fn set_stroke(cfg: &mut SymbolConfig, value: [u8; 3]) {
    cfg.stroke_color = value;
}
fn set_text(cfg: &mut SymbolConfig, value: [u8; 3]) {
    cfg.text_color = value;
}
fn set_fill(cfg: &mut SymbolConfig, value: [u8; 3]) {
    cfg.fill_color = value;
}
fn set_dot(cfg: &mut SymbolConfig, value: [u8; 3]) {
    cfg.origin_dot_color = value;
}
fn set_pin(cfg: &mut SymbolConfig, value: [u8; 3]) {
    cfg.pin_color = value;
}

/// A row of swatches plus the current hex value. The setter is a plain fn
/// pointer so the same control serves every colour field.
fn color_picker(
    id: &'static str,
    current: [u8; 3],
    setter: ColorSetter,
    cx: &mut Context<LcscSeekToolsUi>,
) -> impl IntoElement {
    let mut row = div().flex().flex_row().items_center().gap(px(5.0));
    for (index, color) in PALETTE.iter().copied().enumerate() {
        let selected = color == current;
        row = row.child(
            div()
                .id(format!("{id}-{index}"))
                .size(px(20.0))
                .rounded(px(4.0))
                .bg(rgba(color))
                .border(px(2.0))
                .border_color(if selected {
                    theme::primary()
                } else {
                    theme::border()
                })
                .cursor_pointer()
                .hover(|style| style.opacity(0.8))
                .on_click(cx.listener(move |this, _event: &ClickEvent, _window, cx| {
                    let mut next = this.symbol.clone();
                    setter(&mut next, color);
                    this.set_symbol_config(next, cx);
                })),
        );
    }
    row.child(
        div()
            .ml(px(6.0))
            .text_size(px(theme::FONT_SMALL))
            .text_color(theme::text_tertiary())
            .child(hex(current)),
    )
}

/// A small schematic drawn entirely with positioned divs. gpui renders SVG as
/// a single-colour alpha mask, so a multi-colour symbol has to be composed from
/// ordinary elements instead.
fn preview_canvas(cfg: &SymbolConfig) -> Div {
    let stroke = rgba(cfg.stroke_color);
    let text = rgba(cfg.text_color);
    let pin = rgba(cfg.pin_color);
    let paper = rgba([250, 250, 250]);
    let fill = if cfg.fill_enabled {
        rgba(cfg.fill_color)
    } else {
        paper
    };
    let line = match cfg.line_width {
        LineWidth::Thin => 1.0f32,
        LineWidth::Medium => 2.0,
        LineWidth::Thick => 3.0,
    };
    let half = line / 2.0;
    let is_zigzag = cfg.resistor_style == ResistorStyle::Zigzag;
    let reach = 40.0 + (cfg.pin_length as f32 * 1.5).clamp(0.0, 70.0);
    let left = 120.0 - reach;
    let right = 240.0 + reach;

    let mut canvas = div()
        .relative()
        .w(px(360.0))
        .h(px(150.0))
        .bg(paper)
        .rounded(px(theme::RADIUS_SM))
        .border(px(1.0))
        .border_color(theme::border())
        .overflow_hidden();

    // Faint centre line, then the two pin leads and their end dots.
    canvas = canvas
        .child(
            div()
                .absolute()
                .left(px(0.0))
                .top(px(75.0))
                .w(px(360.0))
                .h(px(1.0))
                .bg(rgba([232, 232, 232])),
        )
        .child(
            div()
                .absolute()
                .left(px(left))
                .top(px(75.0 - half))
                .w(px(120.0 - left))
                .h(px(line))
                .bg(pin),
        )
        .child(
            div()
                .absolute()
                .left(px(240.0))
                .top(px(75.0 - half))
                .w(px(right - 240.0))
                .h(px(line))
                .bg(pin),
        )
        .child(
            div()
                .absolute()
                .left(px(left - 2.0))
                .top(px(73.0))
                .size(px(5.0))
                .rounded(px(2.5))
                .bg(pin),
        )
        .child(
            div()
                .absolute()
                .left(px(right - 3.0))
                .top(px(73.0))
                .size(px(5.0))
                .rounded(px(2.5))
                .bg(pin),
        );

    if is_zigzag {
        // gpui renders SVG as an alpha mask filled with currentColor, so a
        // stroke-only SVG (no background rect) becomes one clean solid line.
        // Plain divs cannot draw a diagonal, which is why the old sampled
        // dots are replaced with a real continuous ANSI zig-zag in blue.
        let zigzag = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="120" height="50" viewBox="0 0 120 50"><polyline points="0,25 12,25 20,8 28,42 36,8 44,42 52,8 60,42 68,8 76,42 84,8 92,42 100,8 108,25 120,25" fill="none" stroke="rgb(0,0,0)" stroke-width="{line}" stroke-linejoin="round" stroke-linecap="round"/></svg>"#
        );
        canvas = canvas.child(
            div()
                .absolute()
                .left(px(120.0))
                .top(px(50.0))
                .w(px(120.0))
                .h(px(50.0))
                .child(
                    svg()
                        .data(zigzag.as_bytes())
                        .w(px(120.0))
                        .h(px(50.0))
                        .text_color(theme::primary()),
                ),
        );
    } else {
        canvas = canvas.child(
            div()
                .absolute()
                .left(px(120.0))
                .top(px(50.0))
                .w(px(120.0))
                .h(px(50.0))
                .bg(fill)
                .border(px(line))
                .border_color(stroke),
        );
    }

    canvas = canvas
        .child(
            div()
                .absolute()
                .left(px(120.0))
                .top(px(if is_zigzag { 28.0 } else { 56.0 }))
                .w(px(120.0))
                .flex()
                .justify_center()
                .text_size(px(13.0))
                .text_color(text)
                .child("R1"),
        )
        .child(
            div()
                .absolute()
                .left(px(120.0))
                .top(px(104.0))
                .w(px(120.0))
                .flex()
                .justify_center()
                .text_size(px(11.0))
                .text_color(text)
                .child("10k"),
        );

    if cfg.show_origin_dot {
        canvas = canvas.child(
            div()
                .absolute()
                .left(px(115.0))
                .top(px(95.0))
                .size(px(9.0))
                .rounded(px(4.5))
                .bg(rgba(cfg.origin_dot_color)),
        );
    }

    canvas
}

impl LcscSeekToolsUi {
    pub(crate) fn symbol_settings_page(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let cfg = self.symbol.clone();

        // ---- body shape and stroke weight -------------------------------
        let style_choice = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.0))
            .child(components::selectable(
                "sym-style-rect",
                locale::t("Rectangle (IEC)", "矩形 (国标)"),
                cfg.resistor_style == ResistorStyle::Rectangle,
                cx.listener(|this, _event: &ClickEvent, _window, cx| {
                    let mut next = this.symbol.clone();
                    next.resistor_style = ResistorStyle::Rectangle;
                    this.set_symbol_config(next, cx);
                }),
            ))
            .child(components::selectable(
                "sym-style-zigzag",
                locale::t("Zig-zag (ANSI)", "锯齿 (美标)"),
                cfg.resistor_style == ResistorStyle::Zigzag,
                cx.listener(|this, _event: &ClickEvent, _window, cx| {
                    let mut next = this.symbol.clone();
                    next.resistor_style = ResistorStyle::Zigzag;
                    this.set_symbol_config(next, cx);
                }),
            ));

        let mut width_choice = div().flex().flex_row().items_center().gap(px(6.0));
        for (width, id, label) in [
            (LineWidth::Thin, "sym-line-thin", locale::t("Thin", "细")),
            (
                LineWidth::Medium,
                "sym-line-medium",
                locale::t("Medium", "中"),
            ),
            (LineWidth::Thick, "sym-line-thick", locale::t("Thick", "粗")),
        ] {
            width_choice = width_choice.child(components::selectable(
                id,
                label,
                cfg.line_width == width,
                cx.listener(move |this, _event: &ClickEvent, _window, cx| {
                    let mut next = this.symbol.clone();
                    next.line_width = width;
                    this.set_symbol_config(next, cx);
                }),
            ));
        }

        let shape_card = components::card(
            div()
                .flex()
                .flex_col()
                .w_full()
                .child(components::setting_row(
                    locale::t("Resistor body", "电阻符号样式"),
                    locale::t(
                        "Zig-zag replaces the rectangular body of simple two-pin symbols.",
                        "锯齿画法会把简单两引脚符号的矩形主体替换为折线。",
                    ),
                    style_choice,
                ))
                .child(components::setting_row(
                    locale::t("Outline weight", "边框粗细"),
                    locale::t(
                        "Applies to the body outline and all symbol graphics.",
                        "作用于符号主体边框与所有图形线条。",
                    ),
                    width_choice,
                )),
        );

        // ---- colours and fill -------------------------------------------
        let fill_toggle = components::toggle(
            "sym-fill-enabled",
            cfg.fill_enabled,
            cx.listener(|this, _event: &ClickEvent, _window, cx| {
                let mut next = this.symbol.clone();
                next.fill_enabled = !next.fill_enabled;
                this.set_symbol_config(next, cx);
            }),
        );
        let dot_toggle = components::toggle(
            "sym-dot-enabled",
            cfg.show_origin_dot,
            cx.listener(|this, _event: &ClickEvent, _window, cx| {
                let mut next = this.symbol.clone();
                next.show_origin_dot = !next.show_origin_dot;
                this.set_symbol_config(next, cx);
            }),
        );

        let color_card = components::card(
            div()
                .flex()
                .flex_col()
                .w_full()
                .child(components::setting_row(
                    locale::t("Outline colour", "边框颜色"),
                    locale::t(
                        "Stroke of the body rectangle and graphics.",
                        "符号主体与图形线条的颜色。",
                    ),
                    color_picker("sym-stroke", cfg.stroke_color, set_stroke, cx),
                ))
                .child(components::setting_row(
                    locale::t("Text colour", "文字颜色"),
                    locale::t(
                        "Designators, names and labels.",
                        "元件位号、引脚名与标注文字。",
                    ),
                    color_picker("sym-text", cfg.text_color, set_text, cx),
                ))
                .child(components::setting_row(
                    locale::t("Enable fill", "启用填充"),
                    locale::t(
                        "Off exports a transparent body with only its outline.",
                        "关闭后符号主体透明，只保留轮廓。",
                    ),
                    fill_toggle,
                ))
                .child(components::setting_row(
                    locale::t("Fill colour", "填充颜色"),
                    locale::t("Used only while fill is enabled.", "仅在启用填充时生效。"),
                    color_picker("sym-fill", cfg.fill_color, set_fill, cx),
                ))
                .child(components::setting_row(
                    locale::t("Locating dot", "定位圆点"),
                    locale::t(
                        "Marks the symbol origin inside the exported library.",
                        "在导出的符号原点处绘制定位标记。",
                    ),
                    dot_toggle,
                ))
                .child(components::setting_row(
                    locale::t("Dot colour", "定位圆点颜色"),
                    locale::t(
                        "Used only while the locating dot is on.",
                        "仅在开启定位圆点时生效。",
                    ),
                    color_picker("sym-dot", cfg.origin_dot_color, set_dot, cx),
                )),
        );

        // ---- pins --------------------------------------------------------
        let mut length_choice = div().flex().flex_row().items_center().gap(px(6.0));
        for (mil, id, label) in [
            (0.0f64, "sym-pin-auto", locale::t("Source", "跟随原始")),
            (100.0, "sym-pin-100", "100 mil"),
            (200.0, "sym-pin-200", "200 mil"),
            (250.0, "sym-pin-250", "250 mil"),
            (300.0, "sym-pin-300", "300 mil"),
        ] {
            let value = mil / MILS_PER_SYMBOL_UNIT;
            length_choice = length_choice.child(components::selectable(
                id,
                label,
                (cfg.pin_length - value).abs() < 0.001,
                cx.listener(move |this, _event: &ClickEvent, _window, cx| {
                    let mut next = this.symbol.clone();
                    next.pin_length = value;
                    this.set_symbol_config(next, cx);
                }),
            ));
        }

        let pin_card = components::card(
            div()
                .flex()
                .flex_col()
                .w_full()
                .child(components::setting_row(
                    locale::t("Pin colour", "引脚颜色"),
                    locale::t(
                        "Applied to every pin of the symbol.",
                        "作用于符号的所有引脚。",
                    ),
                    color_picker("sym-pin", cfg.pin_color, set_pin, cx),
                ))
                .child(components::setting_row(
                    locale::t("Pin length", "引脚长度"),
                    locale::t(
                        "In mil; Source keeps the length from the component data (1 symbol unit = 10 mil).",
                        "单位为 mil；跟随原始则不改动元件数据中的长度（1 符号单位 = 10 mil）。",
                    ),
                    length_choice,
                )),
        );

        let reset = components::button(
            "sym-reset",
            locale::t("Restore defaults", "恢复默认"),
            true,
            cx.listener(|this, _event: &ClickEvent, _window, cx| {
                this.set_symbol_config(SymbolConfig::default(), cx);
            }),
        );

        let preview = components::card(
            div()
                .flex()
                .flex_col()
                .w_full()
                .gap(px(theme::SPACE_2))
                .child(
                    div()
                        .px(px(theme::SPACE_4))
                        .pt(px(theme::SPACE_4))
                        .text_size(px(theme::FONT_SMALL))
                        .text_color(theme::text_tertiary())
                        .child(locale::t("Preview", "符号预览")),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .justify_center()
                        .w_full()
                        .pb(px(theme::SPACE_4))
                        .child(preview_canvas(&cfg)),
                ),
        );

        div()
            .flex()
            .flex_col()
            .w_full()
            .child(components::page_header(
                locale::t("Symbol settings", "符号设置"),
                locale::t(
                    "Controls how schematic symbols are drawn in exported Altium libraries.",
                    "设置导出 Altium 原理图库时符号的绘制方式，修改后自动保存。",
                ),
                reset,
            ))
            .child(preview)
            .child(div().h(px(theme::SPACE_6)))
            .child(components::group_title(locale::t("Shape", "符号外观")))
            .child(shape_card)
            .child(div().h(px(theme::SPACE_6)))
            .child(components::group_title(locale::t(
                "Colours & fill",
                "颜色与填充",
            )))
            .child(color_card)
            .child(div().h(px(theme::SPACE_6)))
            .child(components::group_title(locale::t("Pins", "引脚")))
            .child(pin_card)
            .child(div().h(px(theme::SPACE_6)))
            .child(
                div()
                    .text_size(px(theme::FONT_SMALL))
                    .text_color(theme::text_tertiary())
                    .child(locale::t(
                        "These settings apply to Altium SchLib exports. Existing library files are not rewritten until you export again.",
                        "以上设置作用于 Altium 原理图库导出；已生成的库文件需重新导出才会更新。",
                    )),
            )
            .into_any_element()
    }
}
