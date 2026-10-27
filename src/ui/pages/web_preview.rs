//! The Preview tab: the component imported last, shown in an embedded browser.
//!
//! There is no id box any more: the page follows the newest import. Until the
//! browser has the three panels laid out it says so in the preview area, and a
//! component that cannot be looked up says that instead, so an empty rectangle
//! never leaves the user guessing.

use gpui_kit::*;

use crate::ui::app::SeexUi;
use crate::ui::{components, locale, theme, webview};

const BODY: f32 = 20.0;

/// Where the embedded browser sits: under the 52px id row, above the 52px
/// status bar and the central bottom padding, inside the 24px side padding.
pub(crate) fn preview_bounds(window: &Window) -> Bounds<Pixels> {
    let window_bounds = window.bounds();
    let top = 64.0 + 18.0 + 52.0 + 10.0;
    Bounds::new(
        point(px(24.0), px(top)),
        size(
            px((window_bounds.size.width.as_f32() - 48.0).max(320.0)),
            px((window_bounds.size.height.as_f32() - top - 52.0 - 18.0).max(240.0)),
        ),
    )
}

/// The one line the preview area shows while the browser has nothing to draw.
fn notice(text: &'static str, color: Rgba) -> AnyElement {
    div()
        .flex()
        .items_center()
        .justify_center()
        .size_full()
        .text_size(px(BODY))
        .text_color(color)
        .child(text)
        .into_any_element()
}

impl SeexUi {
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

        let mut header = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(12.0))
            .h(px(52.0));
        let mut body = div()
            .flex()
            .flex_1()
            .w_full()
            .min_h(px(0.0))
            .items_center()
            .justify_center();

        match latest {
            Some(id) => {
                header = header
                    .child(components::fixed_label(locale::t(
                        "Previewing:",
                        "当前预览:",
                    )))
                    .child(
                        div()
                            .text_size(px(BODY))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme::primary())
                            .child(id.clone()),
                    )
                    .child(components::button(
                        "preview-refresh",
                        locale::t("Refresh", "刷新"),
                        true,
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
                    ));

                // `show` only reloads when the id differs, so calling it every
                // frame follows a new import without disturbing the current one.
                // It is called even when an earlier attempt failed: the command
                // clears that error when the new id resolves, which is what lets
                // the tab recover instead of staying on "检索失败".
                let bounds = preview_bounds(window);
                let show_error = webview::show(window, &id, bounds).err();

                if let Some(error) = webview::last_error().or(show_error) {
                    body = body.child(notice(
                        locale::t("Search failed", "检索失败"),
                        theme::danger(),
                    ));
                    header = header.child(
                        div()
                            .flex_1()
                            .overflow_hidden()
                            .text_ellipsis()
                            .text_size(px(13.0))
                            .text_color(theme::danger())
                            .child(error),
                    );
                } else if !webview::is_ready() {
                    body = body.child(notice(locale::t("Loading...", "正在加载"), theme::muted()));
                }
            }
            None => {
                // Nothing has been imported yet, so there is no search to fail:
                // say what the tab is waiting for instead.
                webview::hide();
                body = body.child(notice(
                    locale::t(
                        "Import a component id first; it is previewed here.",
                        "请先在「导入」页导入元件编号，这里会自动预览",
                    ),
                    theme::muted(),
                ));
            }
        }

        div()
            .flex()
            .flex_col()
            .w_full()
            .flex_1()
            .gap(px(10.0))
            .child(header)
            .child(body)
            .into_any_element()
    }
}
