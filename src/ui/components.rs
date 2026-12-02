//! Reusable pieces of the LcscSeekTools chrome.
//!
//! Everything is sized off the token set in [`crate::ui::theme`]: 32px controls,
//! 6–10px radii, a 1px hairline, and one blue accent. The visual language is an
//! Ant Design style desktop tool — flat cards on a grey page, no heavy shadows,
//! and state carried by a tint rather than a border.

use gpui_kit::component::Colorize as _;
use gpui_kit::component::{Icon, IconName};
use gpui_kit::*;

use crate::ui::theme;

/// Width of the label column that lines up the fields in a form.
const LABEL_COLUMN_WIDTH: f32 = 180.0;

// ------------------------------------------------------------------ buttons

/// A secondary button: white fill, hairline border, blue on hover.
pub fn button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let element = div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .gap(px(theme::SPACE_2))
        .h(px(theme::CONTROL_H))
        .px(px(theme::SPACE_3))
        .rounded(px(theme::RADIUS_SM))
        .bg(theme::surface())
        .border(px(1.0))
        .border_color(theme::border())
        .text_size(px(theme::FONT_LABEL))
        .font_weight(FontWeight::MEDIUM)
        .text_color(theme::text_secondary())
        .cursor_pointer()
        .child(label.into());

    if enabled {
        element
            .hover(|style| {
                style
                    .bg(theme::surface())
                    .border_color(theme::primary())
                    .text_color(theme::primary())
            })
            .active(|style| style.bg(theme::primary_bg()))
            .on_click(on_click)
    } else {
        element
            .bg(theme::fill())
            .text_color(theme::text_tertiary())
            .opacity(0.6)
    }
}

/// The one filled button on a page.
pub fn primary_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let element = div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .gap(px(theme::SPACE_2))
        .h(px(theme::CONTROL_H))
        .px(px(theme::SPACE_4))
        .rounded(px(theme::RADIUS_SM))
        .bg(theme::primary())
        .text_size(px(theme::FONT_LABEL))
        .font_weight(FontWeight::MEDIUM)
        .text_color(theme::white())
        .cursor_pointer()
        .child(label.into());

    if enabled {
        element
            .hover(|style| style.bg(theme::primary_hover()))
            .active(|style| style.bg(theme::primary_active()))
            .on_click(on_click)
    } else {
        // A grey fill on the grey page would read as plain text, so the
        // disabled state keeps the blue at low opacity instead.
        element
            .bg(theme::primary())
            .text_color(theme::white())
            .opacity(0.38)
    }
}

/// A button that only shows its label on hover — used in dense rows.
pub fn ghost_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .h(px(theme::CONTROL_H))
        .px(px(theme::SPACE_2))
        .rounded(px(theme::RADIUS_SM))
        .text_size(px(theme::FONT_SMALL))
        .text_color(theme::text_secondary())
        .cursor_pointer()
        .hover(|style| style.bg(theme::fill()).text_color(theme::text_color()))
        .child(label.into())
        .on_click(on_click)
}

/// A small button for list rows.
pub fn small_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .h(px(26.0))
        .px(px(theme::SPACE_2))
        .rounded(px(theme::RADIUS_SM))
        .bg(theme::surface())
        .border(px(1.0))
        .border_color(theme::border())
        .text_size(px(theme::FONT_SMALL))
        .text_color(theme::text_secondary())
        .cursor_pointer()
        .hover(|style| {
            style
                .border_color(theme::primary())
                .text_color(theme::primary())
        })
        .child(label.into())
        .on_click(on_click)
}

/// A square icon button, for the header of a card.
pub fn icon_button(
    id: impl Into<ElementId>,
    icon: IconName,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .size(px(28.0))
        .rounded(px(theme::RADIUS_SM))
        .cursor_pointer()
        .hover(|style| style.bg(theme::fill()))
        .child(
            Icon::new(icon)
                .w(px(15.0))
                .h(px(15.0))
                .text_color(theme::text_tertiary()),
        )
        .on_click(on_click)
}

/// A square icon button that stays lit while its setting is on.
///
/// Takes the shared icon catalog rather than the component subset, because the
/// pin glyphs are not among the hundred that ship by default.
pub fn toggle_icon_button(
    id: impl Into<ElementId>,
    icon: gpui_kit::assets::IconName,
    selected: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let element = div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .size(px(28.0))
        .rounded(px(theme::RADIUS_SM))
        .cursor_pointer()
        .child(
            Icon::new(icon)
                .w(px(15.0))
                .h(px(15.0))
                .text_color(if selected {
                    theme::primary()
                } else {
                    theme::text_tertiary()
                }),
        )
        .on_click(on_click);

    if selected {
        element.bg(theme::primary_bg())
    } else {
        element.hover(|style| style.bg(theme::fill()))
    }
}

/// A filter chip. Selected chips take the accent tint; the rest stay neutral.
pub fn selectable(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    selected: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let (background, text, border) = if selected {
        (theme::primary_bg(), theme::primary(), theme::primary())
    } else {
        (theme::fill(), theme::text_secondary(), theme::fill())
    };
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .h(px(28.0))
        .px(px(theme::SPACE_3))
        .rounded(px(theme::RADIUS_SM))
        .bg(background)
        .border(px(1.0))
        .border_color(border)
        .text_size(px(theme::FONT_SMALL))
        .font_weight(FontWeight::MEDIUM)
        .text_color(text)
        .cursor_pointer()
        .hover(move |style| {
            if selected {
                style
            } else {
                style.text_color(theme::text_color())
            }
        })
        .child(label.into())
        .on_click(on_click)
}

/// A navigation entry in the rail: icon, label, optional count, and the pin-rail
/// indicator that marks the current page.
pub fn nav_button(
    id: impl Into<ElementId>,
    icon: IconName,
    label: impl Into<SharedString>,
    selected: bool,
    collapsed: bool,
    badge: Option<usize>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let label: SharedString = label.into();
    let text = if selected {
        theme::nav_text_active()
    } else {
        theme::nav_text()
    };

    let mut element = div()
        .id(id)
        .relative()
        .flex()
        .flex_row()
        .items_center()
        .h(px(34.0))
        .w_full()
        .rounded(px(theme::RADIUS_SM))
        .text_size(px(theme::FONT_LABEL))
        .text_color(text)
        .cursor_pointer()
        .hover(move |style| {
            if selected {
                style
            } else {
                style
                    .bg(theme::nav_hover_bg())
                    .text_color(theme::text_color())
            }
        })
        .on_click(on_click);

    if selected {
        element = element.bg(theme::primary_bg());
    }

    if collapsed {
        element = element.justify_center();
    } else {
        element = element.gap(px(10.0)).px(px(10.0));
    }

    if selected {
        // The signature detail: four small pads stacked down the left edge
        // rather than a solid bar.
        let mut rail = div()
            .absolute()
            .left(px(0.0))
            .top(px(9.0))
            .flex()
            .flex_col()
            .gap(px(3.0));
        for _ in 0..4 {
            rail = rail.child(
                div()
                    .w(px(3.0))
                    .h(px(3.0))
                    .rounded(px(0.5))
                    .bg(theme::nav_text_active()),
            );
        }
        element = element.child(rail);
    }

    element = element.child(
        Icon::new(icon)
            .w(px(16.0))
            .h(px(16.0))
            .text_color(if selected {
                theme::nav_text_active()
            } else {
                theme::text_tertiary()
            }),
    );

    if !collapsed {
        element = element.child(
            div()
                .flex_1()
                .overflow_hidden()
                .text_ellipsis()
                .child(label),
        );
        if let Some(count) = badge {
            element = element.child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .h(px(17.0))
                    .min_w(px(17.0))
                    .px(px(5.0))
                    .rounded(px(9.0))
                    .bg(theme::primary())
                    .text_size(px(11.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme::white())
                    .child(count.to_string()),
            );
        }
    }

    element
}

// -------------------------------------------------------------------- cards

/// A card: white, hairline border, 10px radius, one quiet shadow.
pub fn card(body: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_col()
        .w_full()
        .rounded(px(theme::RADIUS_LG))
        .bg(theme::surface())
        .border(px(1.0))
        .border_color(theme::subtle_border())
        .shadow(theme::card_shadow())
        .overflow_hidden()
        .child(body)
}

/// The same card, stretched to whatever height its column has left.
pub fn card_fill(body: impl IntoElement) -> Div {
    card(body).flex_1().min_h(px(0.0))
}

/// The old name for a card.
pub fn section(body: impl IntoElement) -> impl IntoElement {
    card(body)
}

pub fn section_with_min_height(min_height: f32, body: impl IntoElement) -> impl IntoElement {
    card(body).h(px(min_height)).min_h(px(min_height))
}

pub fn section_fill(body: impl IntoElement) -> Div {
    card_fill(body)
}

/// A card header: title, optional description, and a control on the right.
pub fn card_header(
    title: impl Into<SharedString>,
    desc: impl Into<SharedString>,
    right: impl IntoElement,
) -> impl IntoElement {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(theme::SPACE_3))
        .w_full()
        .px(px(theme::SPACE_4))
        .py(px(theme::SPACE_3))
        .border_b(px(1.0))
        .border_color(theme::subtle_border())
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w(px(0.0))
                .gap(px(1.0))
                .child(
                    div()
                        .text_size(px(theme::FONT_CARD_TITLE))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme::text_color())
                        .child(title.into()),
                )
                .child(
                    div()
                        .text_size(px(theme::FONT_SMALL))
                        .text_color(theme::text_tertiary())
                        .child(desc.into()),
                ),
        )
        .child(div().flex_shrink_0().child(right))
}

/// A title with room for a control on the right-hand edge.
pub fn section_header_inline(
    title: impl Into<SharedString>,
    right: impl IntoElement,
) -> impl IntoElement {
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(theme::SPACE_3))
        .w_full()
        .child(
            div()
                .text_size(px(theme::FONT_CARD_TITLE))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme::text_color())
                .child(title.into()),
        )
        .child(right)
}

/// A panel title with its one-line description underneath.
pub fn section_header(
    title: impl Into<SharedString>,
    desc: impl Into<SharedString>,
) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap(px(2.0))
        .child(
            div()
                .text_size(px(theme::FONT_CARD_TITLE))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme::text_color())
                .child(title.into()),
        )
        .child(
            div()
                .text_size(px(theme::FONT_SMALL))
                .text_color(theme::text_tertiary())
                .child(desc.into()),
        )
}

/// The page title block: 22px title, one line of context, actions on the right.
pub fn page_header(
    title: impl Into<SharedString>,
    desc: impl Into<SharedString>,
    actions: impl IntoElement,
) -> impl IntoElement {
    div()
        .flex()
        .flex_row()
        .items_start()
        .gap(px(theme::SPACE_4))
        .w_full()
        .mb(px(theme::SPACE_4))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w(px(0.0))
                .gap(px(3.0))
                .child(
                    div()
                        .text_size(px(theme::FONT_TITLE))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme::text_color())
                        .child(title.into()),
                )
                .child(
                    div()
                        .text_size(px(theme::FONT_LABEL))
                        .text_color(theme::text_tertiary())
                        .child(desc.into()),
                ),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(theme::SPACE_2))
                .flex_shrink_0()
                .child(actions),
        )
}

/// A compact on/off switch for a setting row.
pub fn toggle(
    id: impl Into<ElementId>,
    checked: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let track = if checked {
        theme::primary()
    } else {
        theme::border()
    };
    div()
        .id(id)
        .flex()
        .flex_row()
        .items_center()
        .w(px(36.0))
        .h(px(20.0))
        .px(px(2.0))
        .rounded(px(10.0))
        .bg(track)
        .cursor_pointer()
        .hover(|style| style.opacity(0.85))
        .child(
            div()
                .size(px(16.0))
                .ml(if checked { px(16.0) } else { px(0.0) })
                .rounded(px(8.0))
                .bg(theme::white()),
        )
        .on_click(on_click)
}

/// A setting row: label and description on the left, control on the right.
pub fn setting_row(
    name: impl Into<SharedString>,
    desc: impl Into<SharedString>,
    control: impl IntoElement,
) -> impl IntoElement {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(theme::SPACE_4))
        .w_full()
        .px(px(theme::SPACE_4))
        .py(px(theme::SPACE_3))
        .border_b(px(1.0))
        .border_color(theme::subtle_border())
        .hover(|style| style.bg(theme::surface_alt()))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w(px(0.0))
                .gap(px(2.0))
                .child(
                    div()
                        .text_size(px(theme::FONT_LABEL))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme::text_color())
                        .child(name.into()),
                )
                .child(
                    div()
                        .text_size(px(theme::FONT_SMALL))
                        .text_color(theme::text_tertiary())
                        .child(desc.into()),
                ),
        )
        .child(div().flex_shrink_0().child(control))
}

/// A section label above a group of cards.
pub fn group_title(label: impl Into<SharedString>) -> impl IntoElement {
    div()
        .w_full()
        .mb(px(theme::SPACE_2))
        .text_size(px(theme::FONT_GROUP))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme::text_tertiary())
        .child(label.into())
}

// ------------------------------------------------------------------- badges

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Success,
    Warning,
    Danger,
    Info,
    Neutral,
}

impl Tone {
    fn colors(self) -> (Rgba, Rgba) {
        match self {
            Tone::Success => (theme::chip_bg(theme::success()), theme::success()),
            Tone::Warning => (theme::chip_bg(theme::warning()), theme::warning()),
            Tone::Danger => (theme::chip_bg(theme::danger()), theme::danger()),
            Tone::Info => (theme::primary_bg(), theme::primary()),
            Tone::Neutral => (theme::fill(), theme::text_secondary()),
        }
    }
}

/// A status pill with a leading dot.
pub fn badge(label: impl Into<SharedString>, tone: Tone) -> impl IntoElement {
    let (background, color) = tone.colors();
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(5.0))
        .h(px(20.0))
        .px(px(7.0))
        .rounded(px(4.0))
        .bg(background)
        .child(div().size(px(5.0)).rounded_full().bg(color))
        .child(
            div()
                .text_size(px(11.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(color)
                .child(label.into()),
        )
}

/// A neutral metadata tag, no dot.
pub fn tag(label: impl Into<SharedString>) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .h(px(20.0))
        .px(px(7.0))
        .rounded(px(4.0))
        .bg(theme::fill())
        .text_size(px(11.5))
        .text_color(theme::text_secondary())
        .child(label.into())
}

/// A rounded counter, sized from its text.
pub fn chip(label: impl Into<SharedString>, color: Rgba) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .h(px(20.0))
        .px(px(7.0))
        .rounded(px(10.0))
        .bg(theme::chip_bg(color))
        .text_size(px(11.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(color)
        .child(label.into())
}

pub fn count_chip(value: usize, color: Rgba) -> impl IntoElement {
    chip(value.to_string(), color)
}

/// A wide, count-bearing pill that heads an action row.
pub fn metric_pill(label: impl Into<SharedString>, value: usize, color: Rgba) -> impl IntoElement {
    let label: SharedString = label.into();
    div()
        .flex()
        .items_center()
        .h(px(24.0))
        .px(px(10.0))
        .rounded(px(6.0))
        .bg(theme::chip_bg(color))
        .text_size(px(theme::FONT_SMALL))
        .font_weight(FontWeight::MEDIUM)
        .text_color(color)
        .child(format!("{label} {value}"))
}

/// The same pill with its text already assembled, for the export metrics.
pub fn pill_text(text: impl Into<SharedString>, color: Rgba) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .h(px(24.0))
        .px(px(10.0))
        .rounded(px(6.0))
        .bg(theme::chip_bg(color))
        .text_size(px(theme::FONT_SMALL))
        .font_weight(FontWeight::MEDIUM)
        .text_color(color)
        .child(text.into())
}

// -------------------------------------------------------------- pin motifs

/// The signature motif: a row of small pads. Used as a card accent and as the
/// divider that marks the current workspace.
pub fn pin_rail(count: usize, color: Rgba) -> impl IntoElement {
    let mut rail = div().flex().flex_row().gap(px(4.0));
    for _ in 0..count {
        rail = rail.child(div().w(px(3.0)).h(px(3.0)).rounded(px(0.5)).bg(color));
    }
    rail
}

/// A progress bar made of pads: the finished ones light up in the accent.
pub fn pin_progress(value: f32, height: f32) -> impl IntoElement {
    const SEGMENTS: usize = 28;
    let value = value.clamp(0.0, 1.0);
    let filled = (value * SEGMENTS as f32).round() as usize;

    let mut bar = div().flex().flex_row().items_center().gap(px(3.0)).w_full();
    for index in 0..SEGMENTS {
        let color = if index < filled {
            theme::primary()
        } else {
            theme::fill()
        };
        bar = bar.child(div().flex_1().h(px(height)).rounded(px(1.0)).bg(color));
    }
    bar
}

/// A progress bar in the theme's primary colour, with its message written
/// inside the track.
pub fn progress_bar(value: f32, message: impl Into<SharedString>) -> impl IntoElement {
    let value = value.clamp(0.0, 1.0);
    let message: SharedString = message.into();
    div()
        .flex()
        .flex_col()
        .gap(px(theme::SPACE_2))
        .flex_1()
        .min_w(px(200.0))
        .child(pin_progress(value, 8.0))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .w_full()
                .text_size(px(theme::FONT_SMALL))
                .text_color(theme::text_secondary())
                .child(message)
                .child(
                    div()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme::text_color())
                        .child(format!("{}%", (value * 100.0).round() as i32)),
                ),
        )
}

// ------------------------------------------------------------------- fields

/// The 180×30 label column that lines up the fields in a form.
pub fn fixed_label(label: impl Into<SharedString>) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .w(px(LABEL_COLUMN_WIDTH))
        .h(px(30.0))
        .text_size(px(theme::FONT_LABEL))
        .text_color(theme::text_secondary())
        .child(label.into())
}

/// The empty column a row without its own label leads with.
pub fn label_gutter() -> impl IntoElement {
    div().w(px(LABEL_COLUMN_WIDTH)).flex_shrink_0()
}

/// A form field label.
pub fn field_label(label: impl Into<SharedString>) -> impl IntoElement {
    div()
        .text_size(px(12.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(theme::text_secondary())
        .child(label.into())
}

/// A list row: white, hairline bottom border, tinted on hover.
pub fn row_frame(body: impl IntoElement) -> impl IntoElement {
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .w_full()
        .px(px(theme::SPACE_4))
        .py(px(theme::SPACE_3))
        .border_b(px(1.0))
        .border_color(theme::subtle_border())
        .hover(|style| style.bg(theme::surface_alt()))
        .child(body)
}

/// The empty state: a small pad grid and one sentence of guidance.
pub fn empty_state(label: impl Into<SharedString>) -> impl IntoElement {
    let mut grid = div().flex().flex_col().gap(px(5.0)).mb(px(theme::SPACE_2));
    for row in 0..3 {
        let mut line = div().flex().flex_row().gap(px(5.0));
        for column in 0..4 {
            let lit = row == 1 && column == 1;
            line = line.child(div().size(px(9.0)).rounded(px(2.0)).bg(if lit {
                theme::primary()
            } else {
                theme::fill()
            }));
        }
        grid = grid.child(line);
    }

    div()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .w_full()
        .py(px(theme::SPACE_6))
        .gap(px(theme::SPACE_1))
        .child(grid)
        .child(
            div()
                .text_size(px(theme::FONT_LABEL))
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme::text_secondary())
                .child(label.into()),
        )
}

// ------------------------------------------------------------------- status

/// The single style for everything the overlay has to say.
pub fn status_box(text: impl Into<SharedString>, accent: Rgba) -> impl IntoElement {
    status_box_shape(accent).child(text.into())
}

/// The same box as a button, for the one thing worth clicking.
pub fn status_button(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    accent: Rgba,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let hover: Hsla = accent.into();
    status_box_shape(accent)
        .id(id)
        .cursor_pointer()
        .hover(move |style| style.bg(hover.lighten(0.12)))
        .on_click(on_click)
        .child(text.into())
}

fn status_box_shape(accent: Rgba) -> Div {
    div()
        .flex()
        .items_center()
        .h(px(34.0))
        .px(px(theme::SPACE_3))
        .rounded(px(theme::RADIUS_MD))
        .bg(accent)
        .border(px(1.0))
        .border_color(accent)
        .overflow_hidden()
        .text_ellipsis()
        .text_size(px(theme::FONT_LABEL))
        .text_color(theme::white())
}

/// Attaches a hover hint. Rather than a floating tooltip — which landed on top
/// of the buttons around it — the text is parked on the view and shown in the
/// overlay, where it cannot cover anything.
pub fn hint(
    element: Stateful<Div>,
    text: impl Into<SharedString>,
    area: crate::ui::app::HintArea,
    cx: &mut Context<crate::ui::app::LcscSeekToolsUi>,
) -> Stateful<Div> {
    let text: SharedString = text.into();
    element.on_hover(cx.listener(move |this, hovered: &bool, _window, cx| {
        if *hovered {
            this.hover_hint = Some((area, text.clone()));
        } else if matches!(&this.hover_hint, Some((_, current)) if current == &text) {
            // Only clear our own hint: the pointer may already be on the next
            // button, which has set its own by now.
            this.hover_hint = None;
        }
        cx.notify();
    }))
}

/// One half of the font picker: the slot's name, the family in use, and the
/// button that opens its picker.
pub fn font_slot_row(
    id: &'static str,
    label: impl Into<SharedString>,
    family: impl Into<SharedString>,
    open: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let marker = if open { "收起" } else { "选择" };
    div()
        .flex()
        .flex_row()
        .items_center()
        .w_full()
        .gap(px(theme::SPACE_3))
        .child(
            div()
                .w(px(64.0))
                .text_size(px(theme::FONT_LABEL))
                .text_color(theme::text_secondary())
                .child(label.into()),
        )
        .child(
            div()
                .flex_1()
                .overflow_hidden()
                .text_ellipsis()
                .text_size(px(theme::FONT_LABEL))
                .text_color(theme::text_color())
                .child(family.into()),
        )
        .child(selectable(format!("{id}-toggle"), marker, open, on_click))
}

/// A single family in the picker list.
pub fn font_row(
    id: impl Into<ElementId>,
    name: impl Into<SharedString>,
    selected: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let name: SharedString = name.into();
    let text = if selected {
        theme::primary()
    } else {
        theme::text_color()
    };
    div()
        .id(id)
        .flex()
        .flex_row()
        .items_center()
        .w_full()
        .px(px(theme::SPACE_3))
        .py(px(6.0))
        .rounded(px(theme::RADIUS_SM))
        .bg(if selected {
            theme::primary_bg()
        } else {
            theme::surface()
        })
        .cursor_pointer()
        .hover(move |style| {
            if selected {
                style
            } else {
                style.bg(theme::surface_alt())
            }
        })
        .child(
            div()
                .flex_1()
                .overflow_hidden()
                .text_ellipsis()
                .text_size(px(theme::FONT_LABEL))
                .text_color(text)
                .child(name.clone()),
        )
        .child(
            div()
                .flex_shrink_0()
                .font_family(name)
                .text_size(px(theme::FONT_LABEL))
                .text_color(text)
                .child("Aa 汉字"),
        )
        .on_click(on_click)
}

/// A top-bar button. Kept for the pages that still ask for one.
pub fn top_bar_button(
    id: impl Into<ElementId>,
    width: f32,
    label: impl Into<SharedString>,
    selected: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let text_color = if selected {
        theme::primary()
    } else {
        theme::text_secondary()
    };
    let background = if selected {
        theme::primary_bg()
    } else {
        theme::surface()
    };

    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .w(px(width))
        .h(px(theme::CONTROL_H))
        .rounded(px(theme::RADIUS_SM))
        .bg(background)
        .hover(|style| style.bg(theme::nav_hover_bg()))
        .cursor_pointer()
        .text_size(px(theme::FONT_LABEL))
        .text_color(text_color)
        .child(label.into())
        .on_click(on_click)
}
