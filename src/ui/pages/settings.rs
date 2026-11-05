//! The Settings page: the two preferences the window owns — the palette and
//! whether the navigation rail is open.

use gpui_kit::*;

use crate::ui::app::{SeexUi, ThemePref};
use crate::ui::{components, locale, theme};

impl SeexUi {
    pub(crate) fn settings_page(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let current = self.theme_pref;

        let theme_choice = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.0))
            .child(components::selectable(
                "theme-light",
                locale::t("Light", "浅色"),
                current == ThemePref::Light,
                cx.listener(|this, _event: &ClickEvent, _window, cx| {
                    this.set_theme_pref(ThemePref::Light, cx);
                }),
            ))
            .child(components::selectable(
                "theme-dark",
                locale::t("Dark", "深色"),
                current == ThemePref::Dark,
                cx.listener(|this, _event: &ClickEvent, _window, cx| {
                    this.set_theme_pref(ThemePref::Dark, cx);
                }),
            ))
            .child(components::selectable(
                "theme-auto",
                locale::t("System", "跟随系统"),
                current == ThemePref::Auto,
                cx.listener(|this, _event: &ClickEvent, _window, cx| {
                    this.set_theme_pref(ThemePref::Auto, cx);
                }),
            ));

        let collapsed = self.nav_collapsed;
        let rail_control = components::button(
            "settings-rail",
            if collapsed {
                locale::t("Expand", "展开侧栏")
            } else {
                locale::t("Collapse", "收起侧栏")
            },
            true,
            cx.listener(|this, _event: &ClickEvent, _window, cx| {
                this.toggle_nav(cx);
            }),
        );

        let appearance = components::card(
            div()
                .flex()
                .flex_col()
                .w_full()
                .child(components::setting_row(
                    locale::t("Theme", "主题"),
                    locale::t(
                        "System follows the Windows light or dark setting.",
                        "跟随系统会在 Windows 切换深色时自动同步。",
                    ),
                    theme_choice,
                ))
                .child(components::setting_row(
                    locale::t("Navigation rail", "导航侧栏"),
                    locale::t(
                        "Collapsed keeps the icons and hides the labels.",
                        "收起后只保留图标，给内容区让出宽度。",
                    ),
                    rail_control,
                )),
        );

        // Only the product name and its version: the version is the one fact
        // this row has to carry, and a description beside it added nothing.
        let about = components::card(
            div()
                .flex()
                .flex_row()
                .items_center()
                .w_full()
                .px(px(theme::SPACE_4))
                .py(px(theme::SPACE_3))
                .child(
                    div()
                        .text_size(px(theme::FONT_LABEL))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme::text_color())
                        .child(format!("SeEx {}", env!("CARGO_PKG_VERSION"))),
                ),
        );

        div()
            .flex()
            .flex_col()
            .w_full()
            .child(components::page_header(
                locale::t("Settings", "设置"),
                locale::t(
                    "Changes take effect immediately and are saved automatically.",
                    "修改后立即生效，并自动保存。",
                ),
                div(),
            ))
            .child(components::group_title(locale::t("Appearance", "外观")))
            .child(appearance)
            .child(div().h(px(theme::SPACE_6)))
            .child(components::group_title(locale::t("About", "关于")))
            .child(about)
            .into_any_element()
    }
}
