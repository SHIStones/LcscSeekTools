//! The Export page: what to write, where to write it, and how the last run went.
//!
//! The settings are split into two cards that sit side by side — the shape of
//! the output on the left, the destination on the right — with the options, the
//! run, and the failed ids stacked underneath.

use gpui_kit::component::input::Input;
use gpui_kit::*;

use crate::ui::app::{FileDialogKind, HintArea, InputSlot, LcscSeekToolsUi};
use crate::ui::locale::Lang;
use crate::ui::{components, locale, theme};

/// The five numbers `render_export_metrics` scraped out of an export result.
fn metric_values(result: &str) -> Vec<(&'static str, String)> {
    let mut metrics: Vec<(&'static str, String)> = Vec::new();
    for line in result.lines().filter(|line| !line.trim().is_empty()) {
        let trimmed = line.trim();
        if let Some(value) = trimmed.strip_prefix("Elapsed:") {
            metrics.push(("Elapsed", value.trim().to_string()));
        } else if trimmed.contains("Total:") {
            for key in ["Total", "Success", "Skipped", "Failed"] {
                if let Some((_, value)) = trimmed.split_once(&format!("{key}:")) {
                    metrics.push((
                        key,
                        value.split('|').next().unwrap_or(value).trim().to_string(),
                    ));
                }
            }
        }
    }
    metrics
}

fn metric_labels() -> [&'static str; 5] {
    match locale::lang() {
        Lang::En => ["Elapsed", "Total", "Success", "Skipped", "Failed"],
        Lang::Zh => ["耗时", "总数", "成功", "跳过", "失败"],
    }
}

fn failed_ids(result: &str) -> Vec<String> {
    result
        .lines()
        .find(|line| line.trim().to_ascii_lowercase().starts_with("failed ids:"))
        .map(|line| crate::extract::extract_lcsc_ids(line))
        .unwrap_or_default()
}

/// The reason a run failed, for the page to show.
///
/// A failed run reports no counts, so without this a failure that never got as far as
/// exporting anything looked like a run that did nothing at all.
fn failure_reason(result: &str) -> Option<String> {
    let mut lines = result.lines().map(str::trim).filter(|l| !l.is_empty());
    let status = lines.clone().find(|line| line.starts_with("Status:"))?;
    if !status.to_ascii_lowercase().contains("failed") {
        return None;
    }
    lines
        .find(|line| {
            ![
                "Status:",
                "Target:",
                "Elapsed:",
                "Failed IDs:",
                "Failed ids:",
                "Targets:",
                "Output directory:",
                "Library name:",
                "Parallel:",
                "Continue on error:",
            ]
            .iter()
            .any(|prefix| line.starts_with(prefix))
        })
        .map(ToOwned::to_owned)
}

impl LcscSeekToolsUi {
    pub(crate) fn export_page(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .w_full()
            .child(self.export_header(cx))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_stretch()
                    .gap(px(theme::SPACE_4))
                    .w_full()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w(px(0.0))
                            .child(self.export_shape_card(cx)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w(px(0.0))
                            .child(self.export_destination_card(window, cx)),
                    ),
            )
            .child(div().h(px(theme::SPACE_4)))
            .child(self.export_options_card(cx))
            .child(div().h(px(theme::SPACE_4)))
            .child(self.export_run_card(cx))
            .child(div().h(px(theme::SPACE_4)))
            .child(self.failed_ids_card(cx))
            .into_any_element()
    }

    fn export_header(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let (matched_count, running) = self
            .state
            .lock()
            .map(|state| (state.matched.len(), state.export_running))
            .unwrap_or((0, false));

        let label = if running {
            locale::t("Running...", "运行中...")
        } else {
            locale::t("Export Library", "导出库")
        };

        components::page_header(
            locale::t("Library export", "库导出"),
            locale::t(
                "Write the queue into a library Altium or KiCad can open directly.",
                "把待导出队列写成 Altium 或 KiCad 可直接打开的库文件。",
            ),
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(theme::SPACE_2))
                .child(components::badge(
                    format!("{} {}", matched_count, locale::t("ready", "个待导出")),
                    if matched_count > 0 {
                        components::Tone::Info
                    } else {
                        components::Tone::Neutral
                    },
                ))
                .child(components::primary_button(
                    "export-library",
                    label,
                    matched_count > 0 && !running,
                    cx.listener(|this, _event: &ClickEvent, _window, cx| {
                        this.start_export();
                        cx.notify();
                    }),
                )),
        )
        .into_any_element()
    }

    fn export_shape_card(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let (target, mode, kicad_mode, merge, append) = self
            .state
            .lock()
            .map(|state| {
                (
                    state.export_target.clone(),
                    state.export_mode.clone(),
                    state.export_kicad_mode.clone(),
                    state.export_merge,
                    state.export_append,
                )
            })
            .unwrap_or_default();

        let is_kicad = target == "kicad";
        let current_mode = if is_kicad {
            kicad_mode.clone()
        } else {
            mode.clone()
        };

        let mut targets = div().flex().flex_row().items_center().gap(px(6.0));
        for (value, label) in [("altium", "Altium"), ("kicad", "KiCad")] {
            let selected = if value == "kicad" {
                is_kicad
            } else {
                !is_kicad
            };
            targets = targets.child(components::selectable(
                format!("target-{value}"),
                label,
                selected,
                cx.listener(move |this, _event: &ClickEvent, _window, cx| {
                    if let Ok(mut state) = this.state.lock() {
                        state.set_export_target(value.to_string());
                    }
                    this.mark_config_dirty();
                    cx.notify();
                }),
            ));
        }

        let modes: [(&'static str, &'static str); 4] = if is_kicad {
            [
                ("full", locale::t("Full", "完整")),
                ("symbol", locale::t("Symbol", "符号")),
                ("footprint", locale::t("Footprint", "封装")),
                ("3d", "3D"),
            ]
        } else {
            [
                ("full", locale::t("Full", "完整")),
                ("schlib", "SchLib"),
                ("pcblib", "PcbLib"),
                ("3d", "3D"),
            ]
        };

        let mut scopes = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(6.0));
        for (value, label) in modes {
            let target = target.clone();
            scopes = scopes.child(components::selectable(
                format!("scope-{value}"),
                label,
                current_mode == value,
                cx.listener(move |this, _event: &ClickEvent, _window, cx| {
                    if let Ok(mut state) = this.state.lock() {
                        if target == "kicad" {
                            state.set_export_kicad_mode(value.to_string());
                        } else {
                            state.set_export_mode(value.to_string());
                        }
                    }
                    this.mark_config_dirty();
                    cx.notify();
                }),
            ));
        }

        // Merge belongs to Altium alone: a KiCad export always writes one named
        // symbol library and one footprint directory, so there is nothing to
        // merge. Append applies to both, with the same meaning in each.
        let mut writes = div().flex().flex_row().items_center().gap(px(6.0));
        if current_mode != "3d" {
            if !is_kicad {
                writes = writes.child(components::hint(
                    components::selectable(
                        "toggle-merge",
                        locale::t("Merge", "合并"),
                        merge,
                        cx.listener(|this, _event: &ClickEvent, _window, cx| {
                            if let Ok(mut state) = this.state.lock() {
                                let next = !state.export_merge;
                                state.set_export_merge(next);
                            }
                            this.mark_config_dirty();
                            cx.notify();
                        }),
                    ),
                    locale::t(
                        "Merge: export all components into one library file",
                        "合并：所有元件输出到同一个库文件",
                    ),
                    HintArea::ExportToggles,
                    cx,
                ));
            }
            writes = writes.child(components::hint(
                components::selectable(
                    "toggle-append",
                    locale::t("Append", "追加"),
                    append,
                    cx.listener(|this, _event: &ClickEvent, _window, cx| {
                        if let Ok(mut state) = this.state.lock() {
                            let next = !state.export_append;
                            state.set_export_append(next);
                        }
                        this.mark_config_dirty();
                        cx.notify();
                    }),
                ),
                locale::t(
                    "Append: add to an existing library instead of overwriting",
                    "追加：向已有库文件追加，而不是覆盖",
                ),
                HintArea::ExportToggles,
                cx,
            ));
        }

        let mut body = div()
            .flex()
            .flex_col()
            .flex_1()
            .gap(px(theme::SPACE_3))
            .w_full()
            .p(px(theme::SPACE_4))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(theme::SPACE_2))
                    .child(components::field_label(locale::t("EDA target", "EDA 目标")))
                    .child(targets),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(theme::SPACE_2))
                    .child(components::field_label(locale::t(
                        "Export scope",
                        "导出范围",
                    )))
                    .child(scopes),
            );

        if current_mode != "3d" {
            body = body.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(theme::SPACE_2))
                    .child(components::field_label(locale::t("Write mode", "写入方式")))
                    .child(writes),
            );
        }

        // The card is stretched to match the destination card beside it, so the
        // note sits at the bottom rather than leaving the space blank.
        let note = if current_mode == "3d" {
            locale::t(
                "A 3D run only downloads models; no library file is written.",
                "3D 只下载模型，不会写入库文件。",
            )
        } else if is_kicad {
            locale::t(
                "KiCad writes a .kicad_sym library plus one footprint folder.",
                "KiCad 会写出一份 .kicad_sym 库和对应的封装目录。",
            )
        } else {
            locale::t(
                "Altium writes a .SchLib and a .PcbLib beside each other.",
                "Altium 会同时写出 .SchLib 与 .PcbLib。",
            )
        };

        body = body.child(div().flex_1()).child(
            div()
                .text_size(px(theme::FONT_SMALL))
                .text_color(theme::text_tertiary())
                .child(note),
        );

        components::card(
            div()
                .flex()
                .flex_col()
                .w_full()
                .h_full()
                .child(components::card_header(
                    locale::t("Output shape", "输出形态"),
                    locale::t(
                        "What gets written, and how it is combined.",
                        "决定写出哪些文件，以及是否合并。",
                    ),
                    div(),
                ))
                .child(body),
        )
        .h_full()
        .into_any_element()
    }

    fn export_destination_card(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let path_input = self.input(InputSlot::ExportPath, window, cx);
        let library_input = self.input(InputSlot::LibraryName, window, cx);
        let parallel_input = self.input(InputSlot::Parallel, window, cx);
        let libpkg_dir_input = self.input(InputSlot::LibPkgDir, window, cx);
        let libpkg_name_input = self.input(InputSlot::LibPkgName, window, cx);
        let libpkg_path_input = self.input(InputSlot::LibPkgPath, window, cx);

        let (target, libpkg, mode, kicad_mode) = self
            .state
            .lock()
            .map(|state| {
                (
                    state.export_target.clone(),
                    state.export_libpkg,
                    state.export_mode.clone(),
                    state.export_kicad_mode.clone(),
                )
            })
            .unwrap_or_default();
        let current_mode = if target == "kicad" { kicad_mode } else { mode };
        let use_libpkg = target != "kicad" && current_mode != "3d" && libpkg;

        let mut body = div()
            .flex()
            .flex_col()
            .gap(px(theme::SPACE_3))
            .w_full()
            .p(px(theme::SPACE_4));

        // The package folder replaces the export directory: a package export
        // never writes to the plain output folder.
        if !use_libpkg {
            body = body.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(theme::SPACE_2))
                    .child(components::field_label(locale::t(
                        "Export directory",
                        "导出目录",
                    )))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(theme::SPACE_2))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .child(Input::new(&path_input).h(px(theme::CONTROL_H))),
                            )
                            .child(components::button(
                                "browse-export-dir",
                                locale::t("Browse", "浏览"),
                                true,
                                cx.listener(|this, _event: &ClickEvent, _window, cx| {
                                    this.start_file_dialog(FileDialogKind::PickExportDir);
                                    cx.notify();
                                }),
                            )),
                    ),
            );
        }

        body = body
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(theme::SPACE_2))
                    .child(components::field_label(locale::t("Library name", "库名称")))
                    .child(Input::new(&library_input).h(px(theme::CONTROL_H))),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(theme::SPACE_2))
                    .child(components::field_label(locale::t(
                        "Parallel jobs",
                        "并行任务数",
                    )))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(theme::SPACE_2))
                            .child(
                                div()
                                    .w(px(72.0))
                                    .child(Input::new(&parallel_input).h(px(theme::CONTROL_H))),
                            )
                            .child(
                                div()
                                    .text_size(px(theme::FONT_SMALL))
                                    .text_color(theme::text_tertiary())
                                    .child(locale::t(
                                        "4–8 is a good default",
                                        "建议 4–8，网络不稳时降到 2",
                                    )),
                            ),
                    ),
            );

        // The fields a package needs. Its toggle lives with the other export
        // options; these rows only exist while it is active for Altium.
        if use_libpkg {
            body = body
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(theme::SPACE_2))
                        .child(components::field_label(locale::t(
                            "Package folder",
                            "存放目录",
                        )))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(theme::SPACE_2))
                                .child(
                                    div().flex_1().min_w(px(0.0)).child(
                                        Input::new(&libpkg_dir_input).h(px(theme::CONTROL_H)),
                                    ),
                                )
                                .child(components::button(
                                    "browse-libpkg-dir",
                                    locale::t("Browse", "浏览"),
                                    true,
                                    cx.listener(|this, _event: &ClickEvent, _window, cx| {
                                        this.start_file_dialog(FileDialogKind::PickLibPkgDir);
                                        cx.notify();
                                    }),
                                )),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(theme::SPACE_2))
                        .child(components::field_label(locale::t(
                            "Package name",
                            "器件库名称",
                        )))
                        .child(Input::new(&libpkg_name_input).h(px(theme::CONTROL_H))),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(theme::SPACE_2))
                        .child(components::field_label(locale::t(
                            "Existing .LibPkg",
                            "已有器件库",
                        )))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(theme::SPACE_2))
                                .child(
                                    div().flex_1().min_w(px(0.0)).child(
                                        Input::new(&libpkg_path_input).h(px(theme::CONTROL_H)),
                                    ),
                                )
                                .child(components::button(
                                    "browse-libpkg-file",
                                    locale::t("Browse", "浏览"),
                                    true,
                                    cx.listener(|this, _event: &ClickEvent, _window, cx| {
                                        this.start_file_dialog(FileDialogKind::PickLibPkgFile);
                                        cx.notify();
                                    }),
                                )),
                        ),
                );
        }

        components::card(
            div()
                .flex()
                .flex_col()
                .w_full()
                .child(components::card_header(
                    locale::t("Destination", "输出位置"),
                    locale::t(
                        "Saved automatically and reused next time.",
                        "设置会自动保存，下次打开沿用。",
                    ),
                    div(),
                ))
                .child(body),
        )
        .h_full()
        .into_any_element()
    }

    fn export_options_card(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let (target, mode, continue_on_error, force, english, libpkg) = self
            .state
            .lock()
            .map(|state| {
                (
                    state.export_target.clone(),
                    state.export_mode.clone(),
                    state.export_continue_on_error,
                    state.export_force,
                    state.export_lcsc_english,
                    state.export_libpkg,
                )
            })
            .unwrap_or_default();

        let mut toggles = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(6.0));

        toggles = toggles
            .child(components::hint(
                components::selectable(
                    "toggle-continue",
                    locale::t("Continue On Error", "出错继续"),
                    continue_on_error,
                    cx.listener(|this, _event: &ClickEvent, _window, cx| {
                        if let Ok(mut state) = this.state.lock() {
                            let next = !state.export_continue_on_error;
                            state.set_export_continue_on_error(next);
                        }
                        this.mark_config_dirty();
                        cx.notify();
                    }),
                ),
                locale::t(
                    "Continue On Error: skip failed components, keep exporting",
                    "出错继续：跳过失败的元件，不中断导出",
                ),
                HintArea::ExportToggles,
                cx,
            ))
            .child(components::hint(
                components::selectable(
                    "toggle-force",
                    locale::t("Force", "强制"),
                    force,
                    cx.listener(|this, _event: &ClickEvent, _window, cx| {
                        if let Ok(mut state) = this.state.lock() {
                            let next = !state.export_force;
                            state.set_export_force(next);
                        }
                        this.mark_config_dirty();
                        cx.notify();
                    }),
                ),
                locale::t(
                    "Force: overwrite components that already exist",
                    "强制：覆盖库中已存在的元件",
                ),
                HintArea::ExportToggles,
                cx,
            ))
            .child(components::hint(
                components::selectable(
                    "toggle-english",
                    locale::t("English metadata", "英文元数据"),
                    english,
                    cx.listener(|this, _event: &ClickEvent, _window, cx| {
                        if let Ok(mut state) = this.state.lock() {
                            let english = !state.export_lcsc_english;
                            state.set_export_lcsc_english(english);
                        }
                        this.mark_config_dirty();
                        cx.notify();
                    }),
                ),
                locale::t(
                    "English metadata: write component fields in English",
                    "英文元数据：元件属性字段使用英文",
                ),
                HintArea::ExportToggles,
                cx,
            ));

        // A 3D run only downloads models, so it has no package to write into.
        if target != "kicad" && mode != "3d" {
            toggles = toggles.child(components::hint(
                components::selectable(
                    "toggle-libpkg",
                    "LibPkg",
                    libpkg,
                    cx.listener(|this, _event: &ClickEvent, _window, cx| {
                        if let Ok(mut state) = this.state.lock() {
                            let next = !state.export_libpkg;
                            state.set_export_libpkg(next);
                        }
                        this.mark_config_dirty();
                        cx.notify();
                    }),
                ),
                locale::t(
                    "LibPkg: export into an AD integrated library package",
                    "集成库包：导出到 AD 的 .LibPkg，始终同时写入 SchLib 与 PcbLib",
                ),
                HintArea::ExportToggles,
                cx,
            ));
        }

        // The explanation for a toggle sits directly under the row. The slot is
        // always here, empty or not: adding and removing the box moved
        // everything below it under the pointer, which took the pointer off the
        // button, which removed the box again.
        let hint = match self.hover_hint.clone() {
            Some((HintArea::ExportToggles, hint)) => Some(hint),
            _ => None,
        };

        let mut body = div()
            .flex()
            .flex_col()
            .gap(px(theme::SPACE_2))
            .w_full()
            .p(px(theme::SPACE_4))
            .child(toggles);

        body = body.child(
            div()
                .h(px(18.0))
                .w_full()
                .text_size(px(theme::FONT_SMALL))
                .text_color(theme::text_tertiary())
                .child(hint.unwrap_or_default()),
        );

        components::card(
            div()
                .flex()
                .flex_col()
                .w_full()
                .child(components::card_header(
                    locale::t("Options", "导出选项"),
                    locale::t(
                        "Hover a chip to see what it changes.",
                        "把指针停在选项上可以看到它的作用。",
                    ),
                    components::badge(
                        if target == "kicad" {
                            "KiCad 9+"
                        } else {
                            "AD 23+"
                        },
                        components::Tone::Info,
                    ),
                ))
                .child(body),
        )
        .into_any_element()
    }

    fn export_run_card(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let _ = cx;
        let (running, result, progress) = self
            .state
            .lock()
            .map(|state| {
                (
                    state.export_running,
                    state.export_last_result.clone(),
                    state.export_progress.as_ref().map(|progress| {
                        (progress.current, progress.total, progress.message.clone())
                    }),
                )
            })
            .unwrap_or((false, None, None));

        let status = if running {
            components::badge(locale::t("Running", "运行中"), components::Tone::Info)
                .into_any_element()
        } else if let Some(result_text) = &result {
            let status_line = result_text
                .lines()
                .map(str::trim)
                .find(|line| line.starts_with("Status:"))
                .unwrap_or_default()
                .to_ascii_lowercase();
            if status_line.contains("failed") {
                components::badge(locale::t("Failed", "失败"), components::Tone::Danger)
                    .into_any_element()
            } else if status_line.contains("errors") {
                components::badge(
                    locale::t("Completed with errors", "部分完成"),
                    components::Tone::Warning,
                )
                .into_any_element()
            } else {
                components::badge(locale::t("Finished", "已完成"), components::Tone::Success)
                    .into_any_element()
            }
        } else {
            components::badge(locale::t("Idle", "待导出"), components::Tone::Neutral)
                .into_any_element()
        };

        let mut body = div()
            .flex()
            .flex_col()
            .gap(px(theme::SPACE_3))
            .w_full()
            .p(px(theme::SPACE_4));

        if let Some(result) = &result {
            let metrics = metric_values(result);
            let mut row = div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(6.0));
            for (index, label) in metric_labels().iter().enumerate() {
                let key = ["Elapsed", "Total", "Success", "Skipped", "Failed"][index];
                let value = metrics
                    .iter()
                    .find(|(name, _)| *name == key)
                    .map(|(_, value)| value.clone())
                    .unwrap_or_else(|| "0".to_string());
                let color = if key == "Elapsed" || key == "Success" {
                    theme::success()
                } else if key == "Failed" && value != "0" {
                    theme::danger()
                } else {
                    theme::text_secondary()
                };
                row = row.child(components::pill_text(format!("{label} {value}"), color));
            }
            body = body.child(row);
        }

        if let Some((current, total, message)) = progress {
            let value = if total > 0 {
                current as f32 / total as f32
            } else {
                0.0
            };
            body = body.child(components::progress_bar(value, message));
        } else if result.is_none() {
            body = body.child(
                div()
                    .text_size(px(theme::FONT_SMALL))
                    .text_color(theme::text_tertiary())
                    .child(locale::t(
                        "Nothing has run yet — press Export Library to start.",
                        "还没有开始导出，点右上角「导出库」即可。",
                    )),
            );
        }

        if let Some(reason) = result.as_deref().and_then(failure_reason) {
            body = body.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(theme::SPACE_2))
                    .w_full()
                    .px(px(theme::SPACE_3))
                    .py(px(theme::SPACE_2))
                    .rounded(px(theme::RADIUS_SM))
                    .bg(theme::chip_bg(theme::danger()))
                    .child(div().size(px(6.0)).rounded_full().bg(theme::danger()))
                    .child(
                        div()
                            .text_size(px(theme::FONT_SMALL))
                            .text_color(theme::danger())
                            .child(reason),
                    ),
            );
        }

        components::card(
            div()
                .flex()
                .flex_col()
                .w_full()
                .child(components::card_header(
                    locale::t("This run", "本次导出"),
                    locale::t(
                        "Counts come from the last finished run.",
                        "统计数字来自最近一次完成的导出。",
                    ),
                    status,
                ))
                .child(body),
        )
        .into_any_element()
    }

    /// The failed components of the last run.
    fn failed_ids_card(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let ids = self.last_failed_ids();
        let count = ids.len();

        let header_right = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(theme::SPACE_2))
            .child(components::chip(
                count.to_string(),
                if count > 0 {
                    theme::danger()
                } else {
                    theme::text_tertiary()
                },
            ))
            .child(components::button(
                "copy-failed-ids",
                locale::t("Copy IDs", "复制 ID"),
                count > 0,
                cx.listener(|this, _event: &ClickEvent, _window, cx| {
                    this.copy_failed_ids(cx);
                }),
            ));

        let body = if ids.is_empty() {
            components::empty_state(locale::t(
                "Nothing failed in the last export.",
                "上次导出没有失败项。",
            ))
            .into_any_element()
        } else {
            let mut chips = div().flex().flex_row().flex_wrap().gap(px(6.0)).w_full();
            for id in &ids {
                chips = chips.child(components::chip(id.clone(), theme::danger()));
            }
            div()
                .id("failed-ids-scroll")
                .flex()
                .flex_col()
                .w_full()
                .max_h(px(120.0))
                .overflow_y_scroll()
                .child(chips)
                .into_any_element()
        };

        components::card(
            div()
                .flex()
                .flex_col()
                .w_full()
                .child(components::card_header(
                    locale::t("Failed IDs", "失败 ID"),
                    locale::t(
                        "Components the last export could not write.",
                        "上次导出未能写入的元件。",
                    ),
                    header_right,
                ))
                .child(div().w_full().p(px(theme::SPACE_4)).child(body)),
        )
        .into_any_element()
    }

    /// Builds the request the egui page built inline and hands it to the same
    /// exporter task.
    fn start_export(&mut self) {
        let request = {
            let Ok(state) = self.state.lock() else {
                return;
            };
            if state.export_running {
                return;
            }
            let ids = state.get_unique_ids();
            if ids.is_empty() {
                return;
            }
            crate::exporter::ExportRequest::from_state(&state, ids)
        };
        crate::exporter::spawn_export(std::sync::Arc::clone(&self.state), request);
    }

    /// The ids the last export failed on.
    fn last_failed_ids(&self) -> Vec<String> {
        self.state
            .lock()
            .ok()
            .and_then(|state| state.export_last_result.clone())
            .map(|result| failed_ids(&result))
            .unwrap_or_default()
    }

    /// Copies the failed ids, the way the Monitor page copies the matched ones.
    fn copy_failed_ids(&mut self, cx: &mut Context<Self>) {
        let ids = self.last_failed_ids();
        if ids.is_empty() {
            self.show_toast_info(locale::t("No failed IDs to copy", "没有可复制的失败 ID"));
        } else {
            crate::ui::app::copy_to_clipboard(&ids.join("\n"));
            let count = ids.len();
            let message = match locale::lang() {
                Lang::En => format!("Copied {count} failed IDs"),
                Lang::Zh => format!("已复制 {count} 个失败 ID"),
            };
            self.show_toast_success(message);
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::failure_reason;

    #[test]
    fn names_the_reason_a_run_failed() {
        let failed = "Status: Failed\nTarget: Altium\nElapsed: 0.01s\n\
            io error: Access is denied. (os error 5)\nTargets: Full\n\
            Output directory: C:/libs\nLibrary name: conn";
        assert_eq!(
            failure_reason(failed).as_deref(),
            Some("io error: Access is denied. (os error 5)")
        );
    }

    #[test]
    fn says_nothing_about_a_run_that_worked() {
        let ok = "Status: Success\nTarget: Altium\nElapsed: 1.00s\n\
            export Altium batch complete. Total: 1 | Skipped: 0 | Success: 1 | Failed: 0";
        assert_eq!(failure_reason(ok), None);
    }
}
