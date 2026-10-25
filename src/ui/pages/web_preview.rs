//! The Preview tab: the LCSC preview dialog itself, inside an embedded browser.
//!
//! The page only draws a small ID row; the three panels below it are the real
//! web implementation in a WebView2 child window (see [`crate::ui::webview`]).

use gpui_kit::component::input::Input;
use gpui_kit::*;

use crate::ui::app::{InputSlot, SeexUi};
use crate::ui::{components, locale, theme, webview};

pub(crate) const DEFAULT_PREVIEW_ID: &str = "C2766246";

/// Where the embedded browser sits: under the 52px ID row, above the 52px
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

fn normalize_lcsc_id(raw: &str) -> Option<String> {
    let trimmed = raw.trim().to_ascii_uppercase();
    let digits = trimmed.strip_prefix('C')?;
    if digits.is_empty() || digits.len() > 12 || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    Some(format!("C{digits}"))
}

impl SeexUi {
    pub(crate) fn web_preview_page(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let input = self.input(InputSlot::PreviewId, window, cx);

        let id = self.web_preview_id.clone().unwrap_or_else(|| {
            let raw = self.input_value(InputSlot::PreviewId, cx);
            normalize_lcsc_id(&raw).unwrap_or_else(|| DEFAULT_PREVIEW_ID.to_string())
        });
        if self.web_preview_id.is_none() {
            self.web_preview_id = Some(id.clone());
        }

        let web_bounds = preview_bounds(window);
        if self.web_preview_error.is_none() {
            if let Some(error) = webview::last_error() {
                self.web_preview_error = Some(error);
            }
        }
        if self.web_preview_error.is_none() {
            if let Err(error) = webview::show(window, &id, web_bounds) {
                self.web_preview_error = Some(error);
            }
        }

        let mut header = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(12.0))
            .h(px(52.0))
            .child(components::fixed_label(locale::t("LCSC ID", "立创编号")))
            .child(div().w(px(220.0)).child(Input::new(&input).h(px(32.0))))
            .child(components::button(
                "web-preview-load",
                locale::t("Load", "加载"),
                true,
                cx.listener(|this, _event: &ClickEvent, _window, cx| {
                    let raw = this.input_value(InputSlot::PreviewId, cx);
                    let Some(id) = normalize_lcsc_id(&raw) else {
                        this.show_toast_error(locale::t(
                            "Enter an LCSC ID such as C2766246.",
                            "请输入立创编号，例如 C2766246。",
                        ));
                        cx.notify();
                        return;
                    };
                    this.web_preview_id = Some(id.clone());
                    this.web_preview_error = None;
                    if let Err(error) = webview::load(&id) {
                        this.web_preview_error = Some(error);
                    }
                    cx.notify();
                }),
            ));
        if let Some(error) = self.web_preview_error.clone() {
            header = header.child(
                div()
                    .text_size(px(13.0))
                    .text_color(theme::danger())
                    .child(error),
            );
        }

        let body = div().flex_1().w_full().min_h(px(0.0));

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
