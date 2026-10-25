//! The More page: appearance preferences only.

use gpui_kit::*;

use crate::ui::app::SeexUi;
use crate::ui::{components, locale, theme};

const MORE_PANEL_HEIGHT: f32 = 300.0;
const BODY: f32 = 20.0;

/// The twelve presets, in the order the egui grid listed them.
const PRESETS: [(&str, &str, &str); 12] = [
    ("ocean", "Ocean", "海洋"),
    ("graphite", "Graphite", "石墨"),
    ("forest", "Forest", "森林"),
    ("amber", "Amber", "琥珀"),
    ("rose", "Rose", "玫瑰"),
    ("violet", "Violet", "紫罗兰"),
    ("teal", "Teal", "青色"),
    ("cobalt", "Cobalt", "钴蓝"),
    ("sunset", "Sunset", "日落"),
    ("mint", "Mint", "薄荷"),
    ("indigo", "Indigo", "靛蓝"),
    ("coral", "Coral", "珊瑚"),
];

impl SeexUi {
    pub(crate) fn more_page(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let mut grid = div().flex().flex_col().w_full().gap(px(12.0));
        for row in PRESETS.chunks(4) {
            let mut line = div().flex().flex_row().w_full().gap(px(12.0));
            for (id, en, zh) in row {
                let id = *id;
                line = line.child(components::theme_button(
                    format!("theme-{id}"),
                    locale::t(en, zh),
                    self.theme_preset == id,
                    cx.listener(move |this, _event: &ClickEvent, _window, cx| {
                        this.theme_preset = id.to_string();
                        crate::ui::theme::set_theme_index(crate::ui::theme::theme_index(id));
                        this.mark_config_dirty();
                        cx.notify();
                    }),
                ));
            }
            grid = grid.child(line);
        }

        components::section_with_min_height(
            MORE_PANEL_HEIGHT,
            div()
                .flex()
                .flex_col()
                .w_full()
                .gap(px(10.0))
                .child(components::section_header(
                    locale::t("Preferences", "偏好设置"),
                    locale::t("Choose what SeEx displays.", "选择显示内容。"),
                ))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_start()
                        .w_full()
                        .gap(px(12.0))
                        .child(
                            div()
                                .w(px(72.0))
                                .h(px(38.0))
                                .flex()
                                .items_center()
                                .text_size(px(BODY))
                                .text_color(theme::muted())
                                .child(locale::t("Theme:", "主题:")),
                        )
                        .child(div().flex_1().child(grid)),
                ),
        )
        .into_any_element()
    }
}
