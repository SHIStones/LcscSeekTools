//! The Monitor page: paste the LCSC ids, import them, and review what matched.
//!
//! The layout follows the card language of the rest of the window: a page
//! header, one card that takes the input, a row of three stat cards, and the
//! matched list below it.

use gpui_kit::component::input::Textarea;
use gpui_kit::*;

use crate::ui::app::{LcscSeekToolsUi, ManualImportStatus};
use crate::ui::{components, locale, theme};

const BODY: f32 = theme::FONT_BODY;

impl LcscSeekToolsUi {
    pub(crate) fn monitor_page(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .w_full()
            .child(self.monitor_header(cx))
            .child(self.manual_import_card(cx))
            .child(div().h(px(theme::SPACE_4)))
            .child(self.monitor_stats(cx))
            .child(div().h(px(theme::SPACE_4)))
            .child(self.matched_card(cx))
            .into_any_element()
    }

    fn monitor_header(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let matched_count = self
            .state
            .lock()
            .map(|state| state.matched.len())
            .unwrap_or(0);

        let actions = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(theme::SPACE_2))
            .child(components::button(
                "copy-ids-top",
                locale::t("Copy IDs", "复制 ID"),
                matched_count > 0,
                cx.listener(|this, _event: &ClickEvent, _window, cx| {
                    this.copy_ids(cx);
                }),
            ))
            .child(components::button(
                "clear-all-top",
                locale::t("Clear all", "清空全部"),
                matched_count > 0,
                cx.listener(|this, _event: &ClickEvent, _window, cx| {
                    if let Ok(mut state) = this.state.lock() {
                        state.clear_all();
                    }
                    this.show_toast_info(locale::t("Cleared all data", "已清空所有数据"));
                    cx.notify();
                }),
            ));

        components::page_header(
            locale::t("Components", "搜索元件"),
            locale::t(
                "Paste LCSC part numbers, then send them to the export queue.",
                "粘贴立创商城的商品编号，解析后加入待导出队列。",
            ),
            actions,
        )
        .into_any_element()
    }

    fn manual_import_card(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let status = match &self.manual_import_status {
            Some(ManualImportStatus::Imported(count)) => Some((
                format!(
                    "{} {}",
                    count,
                    locale::t("unique ID(s) imported.", "个唯一 ID 已导入。")
                ),
                components::Tone::Success,
            )),
            Some(ManualImportStatus::NoIds) => Some((
                locale::t("No LCSC component IDs found.", "未找到立创元件 ID。").to_string(),
                components::Tone::Warning,
            )),
            None => None,
        };

        let mut header_right = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(theme::SPACE_2));
        if let Some((text, tone)) = status {
            header_right = header_right.child(components::badge(text, tone));
        }
        header_right = header_right.child(components::primary_button(
            "import-ids",
            locale::t("Import IDs", "导入 ID"),
            true,
            cx.listener(|this, _event: &ClickEvent, window, cx| {
                this.import_ids(window, cx);
            }),
        ));

        components::card(
            div()
                .flex()
                .flex_col()
                .w_full()
                .child(components::card_header(
                    locale::t("Manual import", "手动导入"),
                    locale::t(
                        "One id per line, or paste a whole page of them.",
                        "每行一个编号，也可以直接粘贴整页内容。",
                    ),
                    header_right,
                ))
                .child(
                    div()
                        .w_full()
                        .p(px(theme::SPACE_4))
                        .child(Textarea::new(&self.import_input).h(px(120.0))),
                ),
        )
        .into_any_element()
    }

    fn monitor_stats(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let _ = cx;
        let (matched, history, target) = self
            .state
            .lock()
            .map(|state| {
                (
                    state.matched.len(),
                    state.history.len(),
                    state.export_target.clone(),
                )
            })
            .unwrap_or_else(|_| (0, 0, "altium".to_string()));
        let (target_name, target_version) = if target == "kicad" {
            ("KiCad", "KiCad 9+")
        } else {
            ("Altium", "AD 23+")
        };

        let mut row = div()
            .flex()
            .flex_row()
            .items_stretch()
            .gap(px(theme::SPACE_3))
            .w_full();

        row = row
            .child(stat_card(
                locale::t("Matched", "匹配结果"),
                matched.to_string(),
                None,
                theme::primary(),
            ))
            .child(stat_card(
                locale::t("History", "历史记录"),
                history.to_string(),
                None,
                theme::purple(),
            ))
            .child(stat_card(
                locale::t("Target", "导出目标"),
                target_name.to_string(),
                Some(target_version),
                theme::green(),
            ));

        row.into_any_element()
    }

    fn matched_card(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let items = self
            .state
            .lock()
            .map(|state| state.matched.clone())
            .unwrap_or_default();

        let header_right = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(theme::SPACE_2))
            .child(components::chip(items.len().to_string(), theme::primary()))
            .child(components::small_button(
                "copy-matched",
                locale::t("Copy", "复制"),
                cx.listener(|this, _event: &ClickEvent, _window, cx| {
                    this.copy_ids(cx);
                }),
            ));

        let mut list = div().flex().flex_col().w_full().min_h(px(200.0));

        if items.is_empty() {
            list = list.child(components::empty_state(locale::t(
                "Nothing imported yet — paste a part number above to start.",
                "还没有导入任何元件，先在上方粘贴商品编号。",
            )));
        } else {
            let mono = self.mono_family.clone();
            for (index, item) in items.iter().enumerate() {
                let id = item.lcsc_id.clone();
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
                                .font_weight(FontWeight::MEDIUM)
                                .text_size(px(BODY))
                                .text_color(theme::primary())
                                .child(item.lcsc_id.clone()),
                        )
                        // When this id came in. Monospaced so the times line up
                        // down the column instead of shifting with each digit.
                        .child(
                            div()
                                .flex_shrink_0()
                                .font_family(mono.clone())
                                .text_size(px(theme::FONT_SMALL))
                                .text_color(theme::text_tertiary())
                                .child(item.last_seen.clone()),
                        )
                        // The id, when it came in, and what can be done with it.
                        // The pasted text it came from is in 历史记录, so it is
                        // not repeated on every row.
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.0))
                                .overflow_hidden()
                                .text_ellipsis()
                                .text_size(px(theme::FONT_SMALL))
                                .text_color(theme::text_tertiary()),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(theme::SPACE_1))
                                .flex_shrink_0()
                                .child(components::small_button(
                                    format!("copy-matched-{index}"),
                                    locale::t("Copy", "复制"),
                                    {
                                        let copied = id.clone();
                                        cx.listener(
                                            move |this, _event: &ClickEvent, _window, cx| {
                                                crate::ui::app::copy_to_clipboard(&copied);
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
                                    cx.listener(move |this, _event: &ClickEvent, _window, cx| {
                                        if let Ok(mut state) = this.state.lock() {
                                            state.delete_matched(index);
                                        }
                                        cx.notify();
                                    }),
                                )),
                        ),
                ));
            }
        }

        components::card(
            div()
                .flex()
                .flex_col()
                .w_full()
                .child(components::card_header(
                    locale::t("Matched", "匹配结果"),
                    locale::t(
                        "Everything queued for the next export.",
                        "下一次导出会用到的全部元件。",
                    ),
                    header_right,
                ))
                .child(list),
        )
        .into_any_element()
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
}

/// One of the three compact figures under the page header.
fn stat_card(
    label: impl Into<SharedString>,
    value: impl Into<SharedString>,
    suffix: Option<&'static str>,
    accent: Rgba,
) -> impl IntoElement {
    let mut figure = div()
        .flex()
        .flex_row()
        .items_baseline()
        .gap(px(theme::SPACE_2))
        .child(
            div()
                .text_size(px(22.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme::text_color())
                .child(value.into()),
        );

    if let Some(suffix) = suffix {
        figure = figure.child(
            div()
                .text_size(px(theme::FONT_SMALL))
                .text_color(theme::text_tertiary())
                .child(suffix),
        );
    }

    div()
        .flex()
        .flex_col()
        .flex_1()
        .gap(px(2.0))
        .px(px(theme::SPACE_4))
        .py(px(theme::SPACE_3))
        .rounded(px(theme::RADIUS_LG))
        .bg(theme::surface())
        .border(px(1.0))
        .border_color(theme::subtle_border())
        .shadow(theme::card_shadow())
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .child(div().size(px(6.0)).rounded_full().bg(accent))
                .child(
                    div()
                        .text_size(px(theme::FONT_SMALL))
                        .text_color(theme::text_tertiary())
                        .child(label.into()),
                ),
        )
        .child(figure)
}
