//! The Preview tab: the component imported last, shown in an embedded browser.
//!
//! There is no id box any more: the page follows the newest import. Until the
//! browser has the three panels laid out it says so in the preview area, and a
//! component that cannot be looked up says that instead, so an empty rectangle
//! never leaves the user guessing.

use gpui_kit::*;

use crate::ui::app::LcscSeekToolsUi;
use crate::ui::{components, locale, theme, webview};

/// The height the page header reserves. The embedded browser is a native child
/// window positioned in window coordinates, so it has to know this exactly —
/// hence a constant rather than whatever the header happens to measure.
pub(crate) const PREVIEW_HEADER: f32 = 74.0;

const TITLE_BAR: f32 = 44.0;
const PAGE_PAD: f32 = 22.0;
const PAGE_SIDE: f32 = 24.0;

/// Where the embedded browser sits: under the title bar and the page header,
/// inside the page padding, stopping short of the bottom edge.
pub(crate) fn preview_bounds(window: &Window, collapsed: bool) -> Bounds<Pixels> {
    let window_bounds = window.bounds();
    let sider = if collapsed { 56.0 } else { 232.0 };
    let left = sider + PAGE_SIDE;
    let top = TITLE_BAR + PAGE_PAD + PREVIEW_HEADER;
    Bounds::new(
        point(px(left), px(top)),
        size(
            px((window_bounds.size.width.as_f32() - left - PAGE_SIDE).max(320.0)),
            px((window_bounds.size.height.as_f32() - top - PAGE_SIDE).max(240.0)),
        ),
    )
}

/// The one line the preview area shows while the browser has nothing to draw.
fn notice(text: impl Into<SharedString>, color: Rgba) -> AnyElement {
    div()
        .flex()
        .items_center()
        .justify_center()
        .size_full()
        .px(px(theme::SPACE_6))
        .text_align(TextAlign::Center)
        .text_size(px(theme::FONT_BODY))
        .text_color(color)
        .child(text.into())
        .into_any_element()
}

/// Turns the resolver's diagnostic into something a user can act on.
///
/// The common case is not a network fault at all — it is a part number that the
/// catalogue does not carry, usually a typo or an id from another vendor.
fn explain(error: &str) -> (SharedString, SharedString) {
    if error.contains("no results found") || error.contains("component not found") {
        (
            locale::t(
                "The LCSC catalogue has no such part number.",
                "立创商城查不到这个编号。",
            )
            .into(),
            locale::t(
                "Check the id for a typo, or copy it straight from the product page.",
                "请检查编号是否输错，或直接从商品页复制。",
            )
            .into(),
        )
    } else {
        (
            locale::t(
                "Could not load the component preview.",
                "无法加载器件预览。",
            )
            .into(),
            SharedString::from(error.to_string()),
        )
    }
}

impl LcscSeekToolsUi {
    pub(crate) fn web_preview_page(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let latest = self
            .state
            .lock()
            .ok()
            .and_then(|state| state.latest_imported.clone());
        let has_latest = latest.is_some();

        let mut title_row = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(theme::SPACE_2));
        let mut body = div()
            .flex()
            .flex_1()
            .w_full()
            .min_h(px(0.0))
            .items_center()
            .justify_center();

        if let Some(id) = latest.clone() {
            title_row = title_row.child(
                div()
                    .flex()
                    .items_center()
                    .h(px(22.0))
                    .px(px(7.0))
                    .rounded(px(4.0))
                    .bg(theme::primary_bg())
                    .text_size(px(theme::FONT_LABEL))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme::primary())
                    .child(id.clone()),
            );
        }

        // `show` only reloads when the id differs, so calling it every frame
        // follows a new import without disturbing the current one. It is called
        // even when an earlier attempt failed: the command clears that error
        // when the new id resolves, which is what lets the tab recover instead
        // of staying on "检索失败".
        if let Some(id) = latest {
            let bounds = preview_bounds(window, self.nav_collapsed);
            let show_error = webview::show(window, &id, bounds).err();

            if let Some(error) = webview::last_error().or(show_error) {
                let (headline, detail) = explain(&error);
                title_row = title_row
                    .child(components::badge(
                        locale::t("Search failed", "检索失败"),
                        components::Tone::Danger,
                    ))
                    .child(
                        div()
                            .flex_1()
                            .overflow_hidden()
                            .text_ellipsis()
                            .text_size(px(theme::FONT_SMALL))
                            .text_color(theme::text_tertiary())
                            .child(detail),
                    );
                body = body.child(notice(headline, theme::danger()));
            } else if !webview::is_ready() {
                body = body.child(notice(locale::t("Loading...", "正在加载"), theme::muted()));
            }
        } else {
            // Nothing has been imported yet, so there is no search to fail:
            // say what the tab is waiting for instead.
            webview::hide();
            body = body.child(notice(
                locale::t(
                    "Import a component id first; it is previewed here.",
                    "请先在「搜索元件」页导入元件编号，这里会自动预览",
                ),
                theme::muted(),
            ));
        }

        let refresh = components::button(
            "preview-refresh",
            locale::t("Refresh", "刷新"),
            has_latest,
            cx.listener(|this, _event: &ClickEvent, _window, cx| {
                let id = this
                    .state
                    .lock()
                    .ok()
                    .and_then(|state| state.latest_imported.clone());
                if let Some(id) = id {
                    let _ = webview::reload(&id);
                }
                cx.notify();
            }),
        );

        // A fixed height rather than `flex_1`: the page lives inside a scroll
        // container, where a flex child would collapse to its content and leave
        // the native browser window floating over the wrong rectangle.
        let body_height = preview_bounds(window, self.nav_collapsed)
            .size
            .height
            .as_f32();

        div()
            .flex()
            .flex_col()
            .w_full()
            .h(px(PREVIEW_HEADER + body_height))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(theme::SPACE_3))
                    .w_full()
                    .h(px(PREVIEW_HEADER))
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
                                    .child(locale::t("Component preview", "器件预览")),
                            )
                            .child(
                                div()
                                    .text_size(px(theme::FONT_LABEL))
                                    .text_color(theme::text_tertiary())
                                    .child(locale::t(
                                        "Symbol, footprint and 3D model, without leaving the app.",
                                        "原理图符号、PCB 封装与 3D 模型，不用跳出到浏览器。",
                                    )),
                            ),
                    )
                    .child(title_row)
                    .child(refresh),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .w_full()
                    .h(px(body_height))
                    .rounded(px(theme::RADIUS_LG))
                    .border(px(1.0))
                    .border_color(theme::subtle_border())
                    .bg(theme::surface())
                    .overflow_hidden()
                    .child(body),
            )
            .into_any_element()
    }
}
