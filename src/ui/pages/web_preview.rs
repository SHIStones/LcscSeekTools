//! The Preview tab: the LCSC preview dialog itself, inside an embedded browser.
//!
//! The page only draws a small ID row; the three panels below it are the real
//! web implementation in a WebView2 child window (see [`crate::ui::webview`]).

use gpui_kit::component::input::Input;
use gpui_kit::*;

use crate::ui::app::{InputSlot, SeexUi};
use crate::ui::{components, locale, theme, webview};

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
            normalize_lcsc_id(&raw).unwrap_or_else(|| "C2766246".to_string())
        });
        if self.web_preview_id.is_none() {
            self.web_preview_id = Some(id.clone());
        }

        // The header row is 52 logical px tall, directly under the 64px top bar
        // and the 18px central padding. The WebView starts below it and ends
        // above the 52px status bar and the bottom padding.
        let window_bounds = window.bounds();
        let top = 64.0 + 18.0 + 52.0 + 10.0;
        let web_bounds = Bounds::new(
            point(px(24.0), px(top)),
            size(
                px((window_bounds.size.width.as_f32() - 48.0).max(320.0)),
                px((window_bounds.size.height.as_f32() - top - 52.0 - 18.0).max(240.0)),
            ),
        );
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

        let status = if let Some(error) = &self.web_preview_error {
            div()
                .flex_1()
                .text_size(px(13.0))
                .text_color(theme::danger())
                .child(error.clone())
        } else {
            div()
                .flex_1()
                .text_size(px(13.0))
                .text_color(theme::muted())
                .child(locale::t(
                    "The browser's own preview implementation, embedded.",
                    "内嵌浏览器自己的预览实现。",
                ))
        };

        let header = div()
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
            ))
            .child(status);

        let body = div()
            .flex_1()
            .w_full()
            .min_h(px(0.0))
            .child(
                div()
                    .text_size(px(13.0))
                    .text_color(theme::muted())
                    .child(locale::t(
                        "The embedded browser opens the LCSC page and keeps its preview dialog.",
                        "内嵌浏览器会打开立创页面并保留其预览弹窗。",
                    )),
            );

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
