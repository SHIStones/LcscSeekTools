//! The Monitor page: manual import, the action row, and the matched list.
//!
//! The matched list takes the height `list_height(ui, 0.24, 3, 54.0)` used to
//! compute against a 900px window.

use gpui_kit::component::input::Textarea;
use gpui_kit::*;

use crate::ui::app::{ManualImportStatus, SeexUi};
use crate::ui::{components, locale, theme};

const MONITOR_PANEL_HEIGHT: f32 = 267.0;
/// Five rows tall, the way the list reads best.
const MATCHED_LIST_HEIGHT: f32 = 270.0;
const BODY: f32 = 20.0;

fn v_space(height: f32) -> impl IntoElement {
    div().h(px(height))
}

impl SeexUi {
    pub(crate) fn monitor_page(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .w_full()
            .child(self.manual_import_panel(cx))
            .child(v_space(10.0))
            .child(self.monitor_actions(cx))
            .child(v_space(10.0))
            .child(self.matched_list(cx))
            .into_any_element()
    }

    fn manual_import_panel(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let status = match &self.manual_import_status {
            Some(ManualImportStatus::Imported(count)) => Some(format!(
                "{} {}",
                count,
                locale::t("unique ID(s) imported.", "个唯一 ID 已导入。")
            )),
            Some(ManualImportStatus::NoIds) => {
                Some(locale::t("No LCSC component IDs found.", "未找到立创元件 ID。").to_string())
            }
            None => None,
        };

        // The button shares the title's line, so the box below gets the room the
        // action row used to take.
        // Fill the card: its 267px minus the 16px padding top and bottom, the
        // 40px title row and the gaps — less one line when a status shows.
        let box_height = if status.is_some() { 151.0 } else { 185.0 };

        let mut body = div()
            .flex()
            .flex_col()
            .w_full()
            .gap(px(10.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .w_full()
                    .gap(px(12.0))
                    .child(
                        div()
                            .text_size(px(BODY))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme::text_color())
                            .child(locale::t("Manual import", "手动导入")),
                    )
                    .child(components::button(
                        "import-ids",
                        locale::t("Import IDs", "导入 ID"),
                        true,
                        cx.listener(|this, _event: &ClickEvent, window, cx| {
                            this.import_ids(window, cx);
                        }),
                    )),
            )
            .child(
                div()
                    .w_full()
                    .h(px(box_height))
                    .child(Textarea::new(&self.import_input).h(px(box_height))),
            );

        if let Some(status) = status {
            body = body.child(
                div()
                    .text_size(px(BODY))
                    .text_color(theme::muted())
                    .child(status),
            );
        }

        components::section_with_min_height(MONITOR_PANEL_HEIGHT, body).into_any_element()
    }

    fn import_ids(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.import_input.read(cx).value().to_string();
        let count = self
            .state
            .lock()
            .map(|mut state| {
                let imported = crate::extract::extract_lcsc_ids(&text);
                let count = imported.len();
                state.import_text(text);
                count
            })
            .unwrap_or(0);
        self.manual_import_status = Some(if count == 0 {
            ManualImportStatus::NoIds
        } else {
            ManualImportStatus::Imported(count)
        });
        self.import_input
            .update(cx, |state, cx| state.set_value("", window, cx));
    }

    fn monitor_actions(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let matched_count = self
            .state
            .lock()
            .map(|state| state.matched.len())
            .unwrap_or(0);

        let clear = if self.clear_confirm {
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(12.0))
                .child(
                    div()
                        .text_size(px(BODY))
                        .text_color(theme::danger())
                        .child(locale::t("Sure?", "确定吗?")),
                )
                .child(components::button(
                    "clear-yes",
                    locale::t("Yes", "是"),
                    true,
                    cx.listener(|this, _event: &ClickEvent, _window, cx| {
                        if let Ok(mut state) = this.state.lock() {
                            state.clear_all();
                        }
                        this.clear_confirm = false;
                        this.show_toast_info(locale::t("Cleared all data", "已清空所有数据"));
                        cx.notify();
                    }),
                ))
                .child(components::button(
                    "clear-no",
                    locale::t("No", "否"),
                    true,
                    cx.listener(|this, _event: &ClickEvent, _window, cx| {
                        this.clear_confirm = false;
                        cx.notify();
                    }),
                ))
        } else {
            div()
                .flex()
                .flex_row()
                .items_center()
                .child(components::button(
                    "clear-all",
                    locale::t("Clear All", "清空全部"),
                    true,
                    cx.listener(|this, _event: &ClickEvent, _window, cx| {
                        this.clear_confirm = true;
                        cx.notify();
                    }),
                ))
        };

        let row = div().flex().flex_col().w_full().gap(px(10.0)).child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(12.0))
                .child(components::metric_pill(
                    locale::t("Matched", "匹配结果"),
                    matched_count,
                    theme::primary(),
                ))
                .child(components::button(
                    "copy-ids",
                    locale::t("Copy IDs", "复制 ID"),
                    true,
                    cx.listener(|this, _event: &ClickEvent, _window, cx| {
                        this.copy_ids(cx);
                    }),
                ))
                .child(clear),
        );

        row.into_any_element()
    }

    fn copy_ids(&mut self, cx: &mut Context<Self>) {
        let ids = self
            .state
            .lock()
            .map(|state| state.get_unique_ids())
            .unwrap_or_default();
        if ids.is_empty() {
            self.show_toast_info(locale::t("No IDs to copy", "没有可复制的 ID"));
        } else {
            crate::ui::app::copy_to_clipboard(&ids.join("\n"));
            let count = ids.len();
            let message = match locale::lang() {
                crate::ui::locale::Lang::En => format!("Copied {count} IDs"),
                crate::ui::locale::Lang::Zh => format!("已复制 {count} 个 ID"),
            };
            self.show_toast_success(message);
        }
        cx.notify();
    }

    fn matched_list(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let items = self
            .state
            .lock()
            .map(|state| state.matched.clone())
            .unwrap_or_default();

        let mut body = div().flex().flex_col().w_full().gap(px(10.0)).child(
            components::section_header_inline(
                locale::t("Matched", "匹配结果"),
                components::count_chip(items.len(), theme::primary()),
            ),
        );

        if items.is_empty() {
            body = body.child(components::empty_state(locale::t(
                "No matches yet",
                "暂无匹配结果",
            )));
        } else {
            let mut list = div()
                .id("matched-list")
                .flex()
                .flex_col()
                .w_full()
                .h(px(MATCHED_LIST_HEIGHT))
                .overflow_y_scroll();
            for (index, item) in items.iter().enumerate() {
                list = list.child(
                    div().mb(px(6.0)).child(components::row_frame(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .w_full()
                            .gap(px(12.0))
                            .child(
                                div()
                                    .text_size(px(BODY))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme::primary())
                                    .child(item.lcsc_id.clone()),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(components::small_button(
                                        format!("copy-matched-{index}"),
                                        locale::t("Copy", "复制"),
                                        {
                                            let id = item.lcsc_id.clone();
                                            cx.listener(
                                                move |this, _event: &ClickEvent, _window, cx| {
                                                    crate::ui::app::copy_to_clipboard(&id);
                                                    this.show_toast_success(locale::t(
                                                        "Copied",
                                                        "已复制",
                                                    ));
                                                    cx.notify();
                                                },
                                            )
                                        },
                                    ))
                                    .child(components::small_button(
                                        format!("delete-matched-{index}"),
                                        locale::t("Delete", "删除"),
                                        cx.listener(
                                            move |this, _event: &ClickEvent, _window, cx| {
                                                if let Ok(mut state) = this.state.lock() {
                                                    state.delete_matched(index);
                                                }
                                                cx.notify();
                                            },
                                        ),
                                    )),
                            ),
                    )),
                );
            }
            body = body.child(list);
        }

        components::section(body).into_any_element()
    }
}
