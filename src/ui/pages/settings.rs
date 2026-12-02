//! The Settings page: the palette, the navigation rail, and the desktop quick
//! widget. Every change is applied immediately and saved automatically.

use gpui_kit::*;

use crate::config::{CloseAction, QuickSize};
use crate::ui::app::{LcscSeekToolsUi, ThemePref};
use crate::ui::{components, locale, theme};

impl LcscSeekToolsUi {
    pub(crate) fn settings_page(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let current = self.theme_pref;
        let quick = self.quick.clone();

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

        // ---- desktop quick widget -------------------------------------
        let master_switch = components::toggle(
            "quick-enabled",
            quick.enabled,
            cx.listener(|this, _event: &ClickEvent, _window, cx| {
                let mut next = this.quick.clone();
                next.enabled = !next.enabled;
                this.set_quick_config(next, cx);
            }),
        );
        let icon_switch = components::toggle(
            "quick-icon",
            quick.icon_visible,
            cx.listener(|this, _event: &ClickEvent, _window, cx| {
                let mut next = this.quick.clone();
                next.icon_visible = !next.icon_visible;
                this.set_quick_config(next, cx);
            }),
        );

        let close_choice = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.0))
            .child(components::selectable(
                "quick-close-quit",
                locale::t("Quit", "直接关闭"),
                quick.close_action == CloseAction::Quit,
                cx.listener(|this, _event: &ClickEvent, _window, cx| {
                    let mut next = this.quick.clone();
                    next.close_action = CloseAction::Quit;
                    this.set_quick_config(next, cx);
                }),
            ))
            .child(components::selectable(
                "quick-close-tray",
                locale::t("Stay in tray", "驻留托盘"),
                quick.close_action == CloseAction::Tray,
                cx.listener(|this, _event: &ClickEvent, _window, cx| {
                    let mut next = this.quick.clone();
                    next.close_action = CloseAction::Tray;
                    this.set_quick_config(next, cx);
                }),
            ));

        let mut size_choice = div().flex().flex_row().items_center().gap(px(6.0));
        for (size, id, label) in [
            (
                QuickSize::Small,
                "quick-size-small",
                locale::t("Small", "小"),
            ),
            (
                QuickSize::Medium,
                "quick-size-medium",
                locale::t("Medium", "中"),
            ),
            (
                QuickSize::Large,
                "quick-size-large",
                locale::t("Large", "大"),
            ),
        ] {
            size_choice = size_choice.child(components::selectable(
                id,
                label,
                quick.icon_size == size,
                cx.listener(move |this, _event: &ClickEvent, _window, cx| {
                    let mut next = this.quick.clone();
                    next.icon_size = size;
                    this.set_quick_config(next, cx);
                }),
            ));
        }

        let mut opacity_choice = div().flex().flex_row().items_center().gap(px(6.0));
        for (id, value) in [
            ("quick-op-100", 100u8),
            ("quick-op-85", 85u8),
            ("quick-op-70", 70u8),
            ("quick-op-55", 55u8),
        ] {
            opacity_choice = opacity_choice.child(components::selectable(
                id,
                format!("{value}%"),
                quick.opacity == value,
                cx.listener(move |this, _event: &ClickEvent, _window, cx| {
                    let mut next = this.quick.clone();
                    next.opacity = value;
                    this.set_quick_config(next, cx);
                }),
            ));
        }

        let quick_card = components::card(
            div()
                .flex()
                .flex_col()
                .w_full()
                .child(components::setting_row(
                    locale::t("Desktop quick widget", "悬浮工具栏"),
                    locale::t(
                        "Keep the quick export tool available after closing the window.",
                        "关闭主窗口后，仍可用桌面快捷方式直接导出器件。",
                    ),
                    master_switch,
                ))
                .child(components::setting_row(
                    locale::t("Floating icon", "悬浮图标"),
                    locale::t(
                        "Show the draggable desktop icon; when off, the tray opens the input directly.",
                        "显示可拖动的桌面小图标；关闭后由托盘图标直接打开输入框。",
                    ),
                    icon_switch,
                ))
                .child(components::setting_row(
                    locale::t("Close button", "关闭按钮行为"),
                    locale::t(
                        "Choose what the window's × button does.",
                        "选择点击右上角 × 后的动作。",
                    ),
                    close_choice,
                ))
                .child(components::setting_row(
                    locale::t("Icon size", "图标大小"),
                    locale::t(
                        "Pick a size that suits your display resolution.",
                        "按桌面分辨率选择合适的尺寸。",
                    ),
                    size_choice,
                ))
                .child(components::setting_row(
                    locale::t("Opacity", "不透明度"),
                    locale::t(
                        "How solid the desktop icon looks. The input bar stays opaque for legibility.",
                        "悬浮图标在桌面上的显示浓度；输入框保持不透明以便阅读。",
                    ),
                    opacity_choice,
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
                        .child(format!("LcscSeekTools {}", env!("CARGO_PKG_VERSION"))),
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
            .child(components::group_title(locale::t(
                "Desktop quick widget",
                "悬浮工具栏",
            )))
            .child(quick_card)
            .child(div().h(px(theme::SPACE_6)))
            .child(components::group_title(locale::t("About", "关于")))
            .child(about)
            .into_any_element()
    }
}
