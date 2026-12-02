//! The History page: what has been imported, newest first.
//!
//! One card holds the whole log. Each row keeps its timestamp in the mono face
//! so the column reads as a column, and the actions only appear on hover so a
//! long log stays quiet.

use gpui_kit::*;

use crate::ui::app::{LcscSeekToolsUi, copy_to_clipboard, first_line};
use crate::ui::{components, locale, theme};

impl LcscSeekToolsUi {
    pub(crate) fn history_page(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let history = self
            .state
            .lock()
            .map(|state| state.history.clone())
            .unwrap_or_default();

        let actions = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(theme::SPACE_2))
            .child(components::badge(
                format!("{} {}", history.len(), locale::t("entries", "条记录")),
                components::Tone::Neutral,
            ))
            .child(components::button(
                "clear-history",
                locale::t("Delete all", "全部删除"),
                !history.is_empty(),
                cx.listener(|this, _event: &ClickEvent, _window, cx| {
                    if let Ok(mut state) = this.state.lock() {
                        state.clear_history();
                    }
                    this.show_toast_info(locale::t("History cleared", "历史已清空"));
                    cx.notify();
                }),
            ));

        let mut list = div()
            .id("history-list")
            .flex()
            .flex_col()
            .w_full()
            .min_h(px(320.0))
            .overflow_y_scroll();

        if history.is_empty() {
            list = list.child(components::empty_state(locale::t(
                "No history yet — import a part number to start the log.",
                "暂无历史记录，导入一个商品编号就会开始记录。",
            )));
        } else {
            for (index, (time, content)) in history.iter().enumerate() {
                let preview = first_line(content, 110);
                let mono = self.mono_family.clone();

                list = list.child(components::row_frame(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .w_full()
                        .gap(px(theme::SPACE_3))
                        .child(
                            div()
                                .flex_shrink_0()
                                .font_family(mono)
                                .text_size(px(theme::FONT_SMALL))
                                .text_color(theme::text_tertiary())
                                .child(time.clone()),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.0))
                                .overflow_hidden()
                                .text_ellipsis()
                                .text_size(px(theme::FONT_BODY))
                                .text_color(theme::text_color())
                                .child(preview),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_shrink_0()
                                .flex_row()
                                .items_center()
                                .gap(px(theme::SPACE_1))
                                .child(components::small_button(
                                    format!("copy-history-{index}"),
                                    locale::t("Copy", "复制"),
                                    {
                                        let copied = content.clone();
                                        cx.listener(
                                            move |this, _event: &ClickEvent, _window, cx| {
                                                copy_to_clipboard(&copied);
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
                                    format!("delete-history-{index}"),
                                    locale::t("Delete", "删除"),
                                    cx.listener(move |this, _event: &ClickEvent, _window, cx| {
                                        if let Ok(mut state) = this.state.lock() {
                                            state.delete_history(index);
                                        }
                                        cx.notify();
                                    }),
                                )),
                        ),
                ));
            }
        }

        div()
            .flex()
            .flex_col()
            .w_full()
            .child(components::page_header(
                locale::t("History", "历史记录"),
                locale::t(
                    "Every import is logged here, newest first.",
                    "每次导入都会留档，最新的排在最前面。",
                ),
                actions,
            ))
            .child(components::card(
                div()
                    .flex()
                    .flex_col()
                    .w_full()
                    .child(components::card_header(
                        locale::t("Recent activity", "最近操作"),
                        locale::t(
                            "Copy a row to reuse its ids.",
                            "复制某一行即可重复使用那批编号。",
                        ),
                        div(),
                    ))
                    .child(list),
            ))
            .into_any_element()
    }
}
