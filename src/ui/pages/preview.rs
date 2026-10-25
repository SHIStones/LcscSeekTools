//! The Preview page: the three drawings of the LCEDA "数据手册" dialog.
//!
//! The page itself only owns the ID box, the status line and the three panels;
//! the fetching and rendering happen in [`crate::preview::worker`]. The panels
//! mirror the online viewer: a white or black grid for the drawings, a gradient
//! with the 3D body on the right, the same reset / minus / plus controls, and
//! drag / wheel interaction.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui_kit::component::input::Input;
use gpui_kit::*;

use crate::preview::{
    OVERSCAN, PanelKind, PanelView, PartIndex, PreviewCommand, PreviewEvent, Quality,
};
use crate::ui::app::{InputSlot, PreviewModelUi, PreviewPanelUi, PreviewStatus, SeexUi};
use crate::ui::{components, locale, theme};

const PANEL_SIZE: f32 = 300.0;
const PANEL_GAP: f32 = 18.0;
const PANEL_BORDER: u32 = 0xD9D9D9;
const CONTROL_COLOR: u32 = 0x239BE4;
const CONTROL_HOVER: u32 = 0x239BE41A;
const ZOOM_STEP: f32 = 1.2;
/// How long a drag or wheel gesture may rest before the sharp SVG is rendered.
const PANEL_RENDER_DELAY: Duration = Duration::from_millis(90);

struct PanelSnapshot {
    image: Option<Arc<RenderImage>>,
    error: Option<String>,
    display_offset: [f32; 2],
    display_scale: f32,
    bounds: Arc<Mutex<Option<Bounds<Pixels>>>>,
    index: Option<Arc<PartIndex>>,
    hovered: Option<usize>,
    view: PanelView,
}

impl From<&PreviewPanelUi> for PanelSnapshot {
    fn from(panel: &PreviewPanelUi) -> Self {
        Self {
            image: panel.image.clone(),
            error: panel.error.clone(),
            display_offset: panel.display_offset,
            display_scale: panel.display_scale,
            bounds: panel.bounds.clone(),
            index: panel.index.clone(),
            hovered: panel.hovered,
            view: panel.view,
        }
    }
}

struct ModelSnapshot {
    image: Option<Arc<RenderImage>>,
    error: Option<String>,
    display_offset: [f32; 2],
}

impl From<&PreviewModelUi> for ModelSnapshot {
    fn from(model: &PreviewModelUi) -> Self {
        Self {
            image: model.image.clone(),
            error: model.error.clone(),
            display_offset: model.display_offset,
        }
    }
}

#[derive(Clone, Copy)]
enum ControlIcon {
    Reset,
    Minus,
    Plus,
}

impl SeexUi {
    pub(crate) fn preview_page(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let input = self.input(InputSlot::PreviewId, window, cx);
        let status = self.preview.status.clone();
        let loading = status.is_loading();
        let symbol = PanelSnapshot::from(&self.preview.symbol);
        let footprint = PanelSnapshot::from(&self.preview.footprint);
        let model = ModelSnapshot::from(&self.preview.model);

        let (status_text, status_color) = self.preview_status_text();
        let can_load = !loading;

        let header = components::section(
            div()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(components::section_header(
                    locale::t("Preview", "预览"),
                    locale::t(
                        "The same pin, pad and 3D drawings as the LCSC 数据手册 dialog.",
                        "与立创商城“数据手册”弹窗相同的引脚图、焊盘图和 3D 模型。",
                    ),
                ))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(12.0))
                        .child(components::fixed_label(locale::t("LCSC ID", "立创编号")))
                        .child(div().w(px(220.0)).child(Input::new(&input).h(px(32.0))))
                        .child(components::button(
                            "preview-load",
                            locale::t("Load preview", "加载预览"),
                            can_load,
                            cx.listener(|this, _event: &ClickEvent, _window, cx| {
                                this.load_preview(cx);
                            }),
                        ))
                        .child(
                            div()
                                .flex_1()
                                .overflow_hidden()
                                .text_ellipsis()
                                .text_size(px(14.0))
                                .text_color(status_color)
                                .child(status_text),
                        ),
                ),
        );

        let panels = div()
            .flex()
            .flex_row()
            .items_start()
            .gap(px(PANEL_GAP))
            .child(panel_element(PanelKind::Symbol, symbol, loading, cx))
            .child(panel_element(PanelKind::Footprint, footprint, loading, cx))
            .child(model_panel_element(model, loading, cx));

        div()
            .flex()
            .flex_col()
            .w_full()
            .gap(px(12.0))
            .child(header)
            .child(panels)
            .into_any_element()
    }

    fn preview_status_text(&self) -> (String, Rgba) {
        match &self.preview.status {
            PreviewStatus::Idle => (
                locale::t(
                    "Enter an LCSC ID to load its drawings and 3D model.",
                    "输入立创编号，加载引脚图、焊盘图和 3D 模型。",
                )
                .to_string(),
                theme::muted(),
            ),
            PreviewStatus::Loading => (
                locale::t("Loading preview…", "正在加载预览…").to_string(),
                theme::primary(),
            ),
            PreviewStatus::Ready => {
                let id = self.preview.loaded_id.clone().unwrap_or_default();
                let title = self.preview.title.clone().unwrap_or_default();
                let text = if title.is_empty() {
                    id
                } else {
                    format!("{id} · {title}")
                };
                (text, theme::success())
            }
            PreviewStatus::Failed(message) => (message.clone(), theme::danger()),
        }
    }

    fn load_preview(&mut self, cx: &mut Context<Self>) {
        let raw = self.input_value(InputSlot::PreviewId, cx);
        let Some(id) = normalize_lcsc_id(&raw) else {
            self.show_toast_error(locale::t(
                "Enter an LCSC ID such as C2766246.",
                "请输入立创编号，例如 C2766246。",
            ));
            cx.notify();
            return;
        };
        self.start_preview_load(id, cx);
    }

    fn start_preview_load(&mut self, id: String, cx: &mut Context<Self>) {
        self.preview.generation = self.preview.generation.wrapping_add(1);
        let generation = self.preview.generation;

        // Dropping the old worker closes its command channel, which ends its
        // thread; dropping the task stops delivering its events.
        self.preview.worker = None;
        self.preview.events_task = None;

        self.preview.status = PreviewStatus::Loading;
        self.preview.loaded_id = Some(id.clone());
        self.preview.title = None;
        self.preview.message = None;
        self.preview.symbol = PreviewPanelUi::default();
        self.preview.footprint = PreviewPanelUi::default();
        self.preview.model = PreviewModelUi::default();

        let (event_tx, mut event_rx) = tokio::sync::mpsc::unbounded_channel();
        self.preview.worker = Some(crate::preview::PreviewWorker::spawn(
            generation, id, event_tx,
        ));

        let task = cx.spawn(async move |this, cx| {
            while let Some(event) = event_rx.recv().await {
                let alive = this.update(cx, |this, cx| {
                    this.handle_preview_event(generation, event, cx);
                });
                if alive.is_err() {
                    break;
                }
            }
        });
        self.preview.events_task = Some(task);
        cx.notify();
    }

    fn handle_preview_event(
        &mut self,
        generation: u64,
        event: PreviewEvent,
        cx: &mut Context<Self>,
    ) {
        if generation != self.preview.generation {
            return;
        }

        match event {
            PreviewEvent::DocsReady {
                has_symbol,
                has_footprint,
                symbol_parts,
                footprint_parts,
                message,
                ..
            } => {
                self.preview.symbol.index = if symbol_parts.parts.is_empty() {
                    None
                } else {
                    Some(Arc::new(symbol_parts))
                };
                self.preview.footprint.index = if footprint_parts.parts.is_empty() {
                    None
                } else {
                    Some(Arc::new(footprint_parts))
                };
                self.preview.status = PreviewStatus::Ready;
                self.preview.message = message.clone();
                if !has_symbol {
                    self.preview.symbol.error = Some(message.clone().unwrap_or_else(|| {
                        locale::t(
                            "This component has no symbol drawing.",
                            "该元件没有原理图符号。",
                        )
                        .to_string()
                    }));
                }
                if !has_footprint {
                    self.preview.footprint.error = Some(message.unwrap_or_else(|| {
                        locale::t(
                            "This component has no footprint drawing.",
                            "该元件没有焊盘图。",
                        )
                        .to_string()
                    }));
                }
            }
            PreviewEvent::DocsError { message, .. } => {
                self.preview.status = PreviewStatus::Failed(message.clone());
                self.preview.symbol.error = Some(message.clone());
                self.preview.footprint.error = Some(message);
            }
            PreviewEvent::PanelImage {
                panel, view, image, ..
            } => {
                let slot = self.preview_panel_mut(panel);
                if !same_view(slot.view, view) {
                    // A frame for an older view arrived after the user moved on;
                    // keep the newer target and let its render win.
                    return;
                }
                slot.view = view;
                slot.image = Some(image);
                slot.error = None;
                slot.display_offset = [0.0, 0.0];
                slot.display_scale = 1.0;
                slot.render_task = None;
            }
            PreviewEvent::PanelError { panel, message, .. } => {
                let slot = self.preview_panel_mut(panel);
                slot.image = None;
                slot.error = Some(message);
            }
            PreviewEvent::ModelReady {
                title,
                default_camera,
                ..
            } => {
                self.preview.title = Some(title);
                self.preview.model.default_camera = default_camera;
                self.preview.model.camera = default_camera;
            }
            PreviewEvent::ModelImage { serial, image, .. } => {
                let model = &mut self.preview.model;
                if serial < model.applied_serial {
                    // A draft from before the last applied frame: dropping it
                    // is what stops the view snapping back after a release.
                    return;
                }
                model.applied_serial = serial;
                model.image = Some(image);
                model.error = None;
                if serial == model.serial {
                    model.display_offset = [0.0, 0.0];
                }
            }
            PreviewEvent::ModelError { message, .. } => {
                self.preview.model.image = None;
                self.preview.model.error = Some(message);
            }
        }

        cx.notify();
    }

    fn preview_panel(&self, panel: PanelKind) -> &PreviewPanelUi {
        match panel {
            PanelKind::Symbol => &self.preview.symbol,
            PanelKind::Footprint => &self.preview.footprint,
        }
    }

    fn preview_panel_mut(&mut self, panel: PanelKind) -> &mut PreviewPanelUi {
        match panel {
            PanelKind::Symbol => &mut self.preview.symbol,
            PanelKind::Footprint => &mut self.preview.footprint,
        }
    }

    fn send_panel_render(&self, panel: PanelKind, view: PanelView) {
        if let Some(worker) = &self.preview.worker {
            worker.send(PreviewCommand::RenderPanel {
                generation: self.preview.generation,
                panel,
                view,
            });
        }
    }

    fn send_model_render(&mut self, quality: Quality) {
        self.preview.model.serial = self.preview.model.serial.wrapping_add(1);
        let serial = self.preview.model.serial;
        let camera = self.preview.model.camera;
        let generation = self.preview.generation;
        if let Some(worker) = &self.preview.worker {
            worker.send(PreviewCommand::RenderModel {
                generation,
                serial,
                camera,
                quality,
            });
        }
    }

    /// Restarts the short timer that renders the sharp SVG once a gesture has
    /// stopped. Until it fires, the panel simply transforms the picture it has.
    fn schedule_panel_render(&mut self, panel: PanelKind, cx: &mut Context<Self>) {
        self.preview_panel_mut(panel).render_task = None;
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PANEL_RENDER_DELAY).await;
            this.update(cx, |this, cx| {
                let view = {
                    let slot = this.preview_panel_mut(panel);
                    slot.render_task = None;
                    slot.view
                };
                this.send_panel_render(panel, view);
                cx.notify();
            })
            .ok();
        });
        self.preview_panel_mut(panel).render_task = Some(task);
    }

    /// The pointer position relative to the centre of a panel, in panel pixels.
    fn panel_cursor_offset(&self, panel: PanelKind, position: Point<Pixels>) -> [f32; 2] {
        let bounds = self
            .preview_panel(panel)
            .bounds
            .lock()
            .ok()
            .and_then(|bounds| *bounds);
        let Some(bounds) = bounds else {
            return [0.0, 0.0];
        };
        [
            position.x.as_f32() - bounds.origin.x.as_f32() - PANEL_SIZE / 2.0,
            position.y.as_f32() - bounds.origin.y.as_f32() - PANEL_SIZE / 2.0,
        ]
    }

    /// Finds the pin/pad under the pointer so the panel can highlight it.
    fn hover_panel(&mut self, panel: PanelKind, position: Point<Pixels>, cx: &mut Context<Self>) {
        // Moving between the two drawings must drop the other panel's hover,
        // otherwise its highlight stays stuck on the last pin/pad.
        let other = match panel {
            PanelKind::Symbol => PanelKind::Footprint,
            PanelKind::Footprint => PanelKind::Symbol,
        };
        if self.preview_panel(other).hovered.is_some() {
            self.preview_panel_mut(other).hovered = None;
            cx.notify();
        }

        let (index, view) = {
            let slot = self.preview_panel(panel);
            (slot.index.clone(), slot.view)
        };
        let Some(index) = index else {
            return;
        };
        let Some(bounds) = self
            .preview_panel(panel)
            .bounds
            .lock()
            .ok()
            .and_then(|bounds| *bounds)
        else {
            return;
        };

        let local_x = position.x.as_f32() - bounds.origin.x.as_f32();
        let local_y = position.y.as_f32() - bounds.origin.y.as_f32();
        let hovered =
            if (0.0..=PANEL_SIZE).contains(&local_x) && (0.0..=PANEL_SIZE).contains(&local_y) {
                let zoom = view.zoom.clamp(0.5, 8.0);
                let per_px = index.base_side / zoom / PANEL_SIZE;
                let (center_x, center_y) = index.view_box.center();
                let doc_x = center_x - view.pan_x * per_px + (local_x - PANEL_SIZE / 2.0) * per_px;
                let doc_y = center_y - view.pan_y * per_px + (local_y - PANEL_SIZE / 2.0) * per_px;
                let margin = per_px * 3.0;

                index
                    .parts
                    .iter()
                    .enumerate()
                    .filter(|(_, part)| {
                        doc_x >= part.bounds.x - margin
                            && doc_x <= part.bounds.x + part.bounds.width + margin
                            && doc_y >= part.bounds.y - margin
                            && doc_y <= part.bounds.y + part.bounds.height + margin
                    })
                    .min_by(|(_, a), (_, b)| {
                        let distance = |part: &crate::preview::PinPart| {
                            let center_x = part.bounds.x + part.bounds.width / 2.0;
                            let center_y = part.bounds.y + part.bounds.height / 2.0;
                            (doc_x - center_x).powi(2) + (doc_y - center_y).powi(2)
                        };
                        distance(a)
                            .partial_cmp(&distance(b))
                            .unwrap_or(std::cmp::Ordering::Equal)
                    })
                    .map(|(index, _)| index)
            } else {
                None
            };

        let slot = self.preview_panel_mut(panel);
        if slot.hovered != hovered {
            slot.hovered = hovered;
            cx.notify();
        }
    }

    fn begin_panel_drag(
        &mut self,
        panel: PanelKind,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let slot = self.preview_panel_mut(panel);
        slot.drag = Some(position);
        slot.hovered = None;
        cx.notify();
    }

    fn move_panel_drag(
        &mut self,
        panel: PanelKind,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        {
            let slot = self.preview_panel_mut(panel);
            let Some(last) = slot.drag else {
                return;
            };
            let dx = position.x.as_f32() - last.x.as_f32();
            let dy = position.y.as_f32() - last.y.as_f32();
            slot.drag = Some(position);
            slot.view.pan_x += dx;
            slot.view.pan_y += dy;
            slot.display_offset[0] += dx;
            slot.display_offset[1] += dy;
        }
        self.schedule_panel_render(panel, cx);
        cx.notify();
    }

    fn end_panel_drag(&mut self, panel: PanelKind, cx: &mut Context<Self>) {
        let view = {
            let slot = self.preview_panel_mut(panel);
            if slot.drag.take().is_none() {
                return;
            }
            slot.render_task = None;
            slot.view
        };
        self.send_panel_render(panel, view);
        cx.notify();
    }

    fn zoom_panel_wheel(
        &mut self,
        panel: PanelKind,
        delta_y: f32,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let cursor = self.panel_cursor_offset(panel, position);
        // Windows reports a positive delta when the wheel rolls up/away; the
        // online viewer zooms in for that direction.
        let factor = ZOOM_STEP.powf(delta_y / 120.0);
        let changed = {
            let slot = self.preview_panel_mut(panel);
            let old_zoom = slot.view.zoom;
            slot.view = slot.view.zoom_by(factor);
            let actual = slot.view.zoom / old_zoom;
            if (actual - 1.0).abs() < 1e-4 {
                false
            } else {
                // Keep the point under the pointer fixed, like the online
                // viewer's wheel zoom.
                slot.view.pan_x = (slot.view.pan_x - cursor[0]) * actual + cursor[0];
                slot.view.pan_y = (slot.view.pan_y - cursor[1]) * actual + cursor[1];
                slot.display_offset[0] = (slot.display_offset[0] - cursor[0]) * actual + cursor[0];
                slot.display_offset[1] = (slot.display_offset[1] - cursor[1]) * actual + cursor[1];
                slot.display_scale *= actual;
                slot.render_task = None;
                true
            }
        };
        if changed {
            self.schedule_panel_render(panel, cx);
            cx.notify();
        }
    }

    fn zoom_panel_step(&mut self, panel: PanelKind, factor: f32, cx: &mut Context<Self>) {
        let (view, changed) = {
            let slot = self.preview_panel_mut(panel);
            let old_zoom = slot.view.zoom;
            slot.view = slot.view.zoom_by(factor);
            let actual = slot.view.zoom / old_zoom;
            if (actual - 1.0).abs() < 1e-4 {
                (slot.view, false)
            } else {
                slot.display_scale *= actual;
                slot.display_offset[0] *= actual;
                slot.display_offset[1] *= actual;
                slot.render_task = None;
                (slot.view, true)
            }
        };
        if changed {
            self.send_panel_render(panel, view);
            cx.notify();
        }
    }

    fn reset_panel(&mut self, panel: PanelKind, cx: &mut Context<Self>) {
        let view = {
            let slot = self.preview_panel_mut(panel);
            slot.view = PanelView::fitted();
            slot.display_offset = [0.0, 0.0];
            slot.display_scale = 1.0;
            slot.render_task = None;
            slot.hovered = None;
            slot.view
        };
        self.send_panel_render(panel, view);
        cx.notify();
    }

    fn begin_model_drag(
        &mut self,
        button: MouseButton,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.preview.model.drag = Some((button, position));
        cx.notify();
    }

    fn move_model_drag(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        // The pointer entering the 3D panel ends any 2D pin/pad highlight.
        if self.preview.symbol.hovered.is_some() || self.preview.footprint.hovered.is_some() {
            self.preview.symbol.hovered = None;
            self.preview.footprint.hovered = None;
            cx.notify();
        }
        let Some((button, last)) = self.preview.model.drag else {
            return;
        };
        let dx = position.x.as_f32() - last.x.as_f32();
        let dy = position.y.as_f32() - last.y.as_f32();

        match button {
            MouseButton::Left => {
                let camera = &mut self.preview.model.camera;
                camera.yaw -= dx * 0.4;
                camera.pitch = (camera.pitch + dy * 0.3).clamp(-85.0, 85.0);
            }
            MouseButton::Right => {
                self.preview.model.camera.pan[0] += dx;
                self.preview.model.camera.pan[1] += dy;
                // Move the already-rendered frame with the pointer; the worker
                // catches up and the frame is reset when it lands.
                self.preview.model.display_offset[0] += dx;
                self.preview.model.display_offset[1] += dy;
            }
            _ => {}
        }

        self.preview.model.drag = Some((button, position));
        if self.preview.model.last_draft.elapsed() >= Duration::from_millis(16) {
            self.preview.model.last_draft = Instant::now();
            self.send_model_render(Quality::Draft);
        }
        cx.notify();
    }

    fn end_model_drag(&mut self, cx: &mut Context<Self>) {
        if self.preview.model.drag.take().is_some() {
            self.preview.model.final_task = None;
            self.send_model_render(Quality::Final);
        }
        cx.notify();
    }

    fn zoom_model_wheel(&mut self, delta_y: f32, cx: &mut Context<Self>) {
        let factor = 1.15f32.powf(delta_y / 120.0);
        let zoom = &mut self.preview.model.camera.zoom;
        *zoom = (*zoom * factor).clamp(0.3, 6.0);
        self.send_model_render(Quality::Draft);
        self.schedule_model_final(cx);
        cx.notify();
    }

    fn schedule_model_final(&mut self, cx: &mut Context<Self>) {
        self.preview.model.final_task = None;
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(180))
                .await;
            this.update(cx, |this, cx| {
                this.send_model_render(Quality::Final);
                cx.notify();
            })
            .ok();
        });
        self.preview.model.final_task = Some(task);
    }

    fn reset_model(&mut self, cx: &mut Context<Self>) {
        self.preview.model.camera = self.preview.model.default_camera;
        self.preview.model.display_offset = [0.0, 0.0];
        self.preview.model.final_task = None;
        self.send_model_render(Quality::Final);
        cx.notify();
    }
}

pub(crate) fn normalize_lcsc_id(raw: &str) -> Option<String> {
    let trimmed = raw.trim().to_ascii_uppercase();
    let digits = trimmed.strip_prefix('C')?;
    if digits.is_empty() || digits.len() > 12 || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    Some(format!("C{digits}"))
}

fn scroll_delta_y(event: &ScrollWheelEvent) -> f32 {
    match event.delta {
        ScrollDelta::Pixels(delta) => delta.y.as_f32(),
        ScrollDelta::Lines(delta) => delta.y * 40.0,
    }
}

fn same_view(a: PanelView, b: PanelView) -> bool {
    (a.zoom - b.zoom).abs() < 1e-4
        && (a.pan_x - b.pan_x).abs() < 0.5
        && (a.pan_y - b.pan_y).abs() < 0.5
}

fn panel_element(
    panel: PanelKind,
    snapshot: PanelSnapshot,
    loading: bool,
    cx: &mut Context<SeexUi>,
) -> AnyElement {
    let (english, chinese) = panel.label();
    let label = locale::t(english, chinese);
    let background = if panel == PanelKind::Symbol {
        rgb(0xFFFFFF)
    } else {
        rgb(0x000000)
    };
    let (id, reset_id, minus_id, plus_id) = match panel {
        PanelKind::Symbol => (
            "preview-symbol",
            "preview-symbol-reset",
            "preview-symbol-minus",
            "preview-symbol-plus",
        ),
        PanelKind::Footprint => (
            "preview-footprint",
            "preview-footprint-reset",
            "preview-footprint-minus",
            "preview-footprint-plus",
        ),
    };

    let mut frame = div()
        .id(id)
        .relative()
        .w(px(PANEL_SIZE))
        .h(px(PANEL_SIZE))
        .bg(background)
        .border(px(1.0))
        .border_color(rgb(PANEL_BORDER))
        .overflow_hidden()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, event: &MouseDownEvent, _window, cx| {
                this.begin_panel_drag(panel, event.position, cx);
            }),
        )
        .on_mouse_move(
            cx.listener(move |this, event: &MouseMoveEvent, _window, cx| {
                if this.preview_panel(panel).drag.is_some() {
                    this.move_panel_drag(panel, event.position, cx);
                } else {
                    this.hover_panel(panel, event.position, cx);
                }
            }),
        )
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(move |this, _event: &MouseUpEvent, _window, cx| {
                this.end_panel_drag(panel, cx);
            }),
        )
        .on_mouse_up_out(
            MouseButton::Left,
            cx.listener(move |this, _event: &MouseUpEvent, _window, cx| {
                this.end_panel_drag(panel, cx);
            }),
        )
        .on_scroll_wheel(
            cx.listener(move |this, event: &ScrollWheelEvent, _window, cx| {
                this.zoom_panel_wheel(panel, scroll_delta_y(event), event.position, cx);
                cx.stop_propagation();
            }),
        );

    let bounds_slot = snapshot.bounds.clone();
    frame = frame.child(
        canvas(
            move |bounds, _window, _cx| {
                if let Ok(mut slot) = bounds_slot.lock() {
                    *slot = Some(bounds);
                }
                bounds
            },
            |_state, _bounds, _window, _cx| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .w(px(PANEL_SIZE))
        .h(px(PANEL_SIZE)),
    );

    let highlight = snapshot.index.as_ref().and_then(|index| {
        let part = index.parts.get(snapshot.hovered?)?;
        if snapshot.display_scale != 1.0 || snapshot.display_offset != [0.0, 0.0] {
            return None;
        }
        let zoom = snapshot.view.zoom.clamp(0.5, 8.0);
        let per_px = index.base_side / zoom / PANEL_SIZE;
        let (center_x, center_y) = index.view_box.center();
        let x = PANEL_SIZE / 2.0 + (part.bounds.x - center_x) / per_px + snapshot.view.pan_x;
        let y = PANEL_SIZE / 2.0 + (part.bounds.y - center_y) / per_px + snapshot.view.pan_y;
        let width = (part.bounds.width / per_px).max(2.0);
        let height = (part.bounds.height / per_px).max(2.0);
        Some((x - 2.0, y - 2.0, width + 4.0, height + 4.0))
    });

    if let Some(image) = snapshot.image {
        // The picture is rasterized with a margin (OVERSCAN) so drags can move
        // it immediately; the transform below is only a preview until the
        // worker returns the sharp drawing for the settled view.
        let size = PANEL_SIZE * OVERSCAN * snapshot.display_scale;
        let left = (PANEL_SIZE - size) / 2.0 + snapshot.display_offset[0];
        let top = (PANEL_SIZE - size) / 2.0 + snapshot.display_offset[1];
        frame = frame.child(
            div()
                .absolute()
                .left(px(left))
                .top(px(top))
                .w(px(size))
                .h(px(size))
                .child(
                    img(image)
                        .w(px(size))
                        .h(px(size))
                        .object_fit(ObjectFit::Fill),
                ),
        );
        if let Some((x, y, width, height)) = highlight {
            let fill = if panel == PanelKind::Symbol {
                rgba(0x239BE466)
            } else {
                rgba(0xFFFFFFB3)
            };
            let border = if panel == PanelKind::Symbol {
                rgb(0x239BE4)
            } else {
                rgb(0xAA44CC)
            };
            frame = frame.child(
                canvas(
                    move |_bounds, _window, _cx| (),
                    move |bounds, _state, window, _cx| {
                        let rect = Bounds::new(
                            bounds.origin + point(px(x), px(y)),
                            gpui_kit::size(px(width), px(height)),
                        );
                        window.paint_quad(PaintQuad {
                            bounds: rect,
                            corner_radii: Corners::all(px(1.0)),
                            background: fill.into(),
                            border_widths: Edges::all(px(2.0)),
                            border_color: border.into(),
                            border_style: BorderStyle::default(),
                        });
                    },
                )
                .absolute()
                .top_0()
                .left_0()
                .w(px(PANEL_SIZE))
                .h(px(PANEL_SIZE)),
            );
        }
    } else if let Some(error) = snapshot.error {
        frame = frame.child(panel_message(error, theme::danger()));
    } else if loading {
        frame = frame.child(panel_message(
            locale::t("Loading…", "正在加载…").to_string(),
            theme::muted(),
        ));
    } else {
        frame = frame.child(panel_message(
            locale::t("Not loaded", "未加载").to_string(),
            theme::muted(),
        ));
    }

    let controls = div()
        .absolute()
        .bottom(px(5.0))
        .right(px(5.0))
        .flex()
        .items_center()
        .gap(px(8.0))
        .occlude()
        .child(icon_button(
            reset_id,
            ControlIcon::Reset,
            cx,
            move |this, cx| this.reset_panel(panel, cx),
        ))
        .child(icon_button(
            minus_id,
            ControlIcon::Minus,
            cx,
            move |this, cx| this.zoom_panel_step(panel, 1.0 / ZOOM_STEP, cx),
        ))
        .child(icon_button(
            plus_id,
            ControlIcon::Plus,
            cx,
            move |this, cx| this.zoom_panel_step(panel, ZOOM_STEP, cx),
        ));

    div()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(
            div()
                .text_size(px(14.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme::text_color())
                .child(label),
        )
        .child(frame.child(controls))
        .into_any_element()
}

fn model_panel_element(
    snapshot: ModelSnapshot,
    loading: bool,
    cx: &mut Context<SeexUi>,
) -> AnyElement {
    let mut frame = div()
        .id("preview-model")
        .relative()
        .w(px(PANEL_SIZE))
        .h(px(PANEL_SIZE))
        .bg(linear_gradient(
            180.0,
            linear_color_stop(rgb(0xBFBFD9), 0.0),
            linear_color_stop(rgb(0x6D6D87), 1.0),
        ))
        .border(px(1.0))
        .border_color(rgb(PANEL_BORDER))
        .overflow_hidden()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, event: &MouseDownEvent, _window, cx| {
                this.begin_model_drag(MouseButton::Left, event.position, cx);
            }),
        )
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(|this, event: &MouseDownEvent, _window, cx| {
                this.begin_model_drag(MouseButton::Right, event.position, cx);
            }),
        )
        .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _window, cx| {
            this.move_model_drag(event.position, cx);
        }))
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(|this, _event: &MouseUpEvent, _window, cx| {
                this.end_model_drag(cx);
            }),
        )
        .on_mouse_up(
            MouseButton::Right,
            cx.listener(|this, _event: &MouseUpEvent, _window, cx| {
                this.end_model_drag(cx);
            }),
        )
        .on_mouse_up_out(
            MouseButton::Left,
            cx.listener(|this, _event: &MouseUpEvent, _window, cx| {
                this.end_model_drag(cx);
            }),
        )
        .on_scroll_wheel(cx.listener(|this, event: &ScrollWheelEvent, _window, cx| {
            this.zoom_model_wheel(scroll_delta_y(event), cx);
            cx.stop_propagation();
        }));

    if let Some(image) = snapshot.image {
        let [offset_x, offset_y] = snapshot.display_offset;
        frame = frame.child(
            div()
                .absolute()
                .left(px(offset_x))
                .top(px(offset_y))
                .w(px(PANEL_SIZE))
                .h(px(PANEL_SIZE))
                .child(
                    img(image)
                        .w(px(PANEL_SIZE))
                        .h(px(PANEL_SIZE))
                        .object_fit(ObjectFit::Fill),
                ),
        );
    } else if let Some(error) = snapshot.error {
        frame = frame.child(panel_message(error, theme::danger()));
    } else if loading {
        frame = frame.child(panel_message(
            locale::t("Loading…", "正在加载…").to_string(),
            theme::muted(),
        ));
    } else {
        frame = frame.child(panel_message(
            locale::t("Not loaded", "未加载").to_string(),
            theme::muted(),
        ));
    }

    frame = frame.child(
        div()
            .absolute()
            .bottom(px(5.0))
            .right(px(5.0))
            .flex()
            .items_center()
            .gap(px(8.0))
            .occlude()
            .child(icon_button(
                "preview-model-reset",
                ControlIcon::Reset,
                cx,
                |this, cx| this.reset_model(cx),
            )),
    );

    div()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(
            div()
                .text_size(px(14.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme::text_color())
                .child(locale::t("3D model", "3D模型")),
        )
        .child(frame)
        .child(
            div()
                .text_size(px(12.0))
                .text_color(theme::muted())
                .child(locale::t(
                    "Drag to rotate · wheel to zoom · right-drag to pan",
                    "拖动旋转 · 滚轮缩放 · 右键平移",
                )),
        )
        .into_any_element()
}

fn panel_message(text: String, color: Rgba) -> AnyElement {
    div()
        .absolute()
        .top_0()
        .left_0()
        .w_full()
        .h_full()
        .flex()
        .items_center()
        .justify_center()
        .p(px(14.0))
        .text_size(px(13.0))
        .text_color(color)
        .child(text)
        .into_any_element()
}

fn icon_button(
    id: &'static str,
    icon: ControlIcon,
    cx: &mut Context<SeexUi>,
    on_click: impl Fn(&mut SeexUi, &mut Context<SeexUi>) + 'static,
) -> AnyElement {
    let color = rgb(CONTROL_COLOR);
    let icon_element = canvas(
        move |bounds, _window, _cx| bounds,
        move |bounds, _prepaint, window, _cx| {
            window.paint_quad(PaintQuad {
                bounds,
                corner_radii: Corners::all(bounds.size.width / 2.0),
                background: rgba(0x00000000).into(),
                border_widths: Edges::all(px(1.4)),
                border_color: color.into(),
                border_style: BorderStyle::default(),
            });

            let half = bounds.size.width / 2.0;
            let center = point(
                bounds.origin.x + half,
                bounds.origin.y + bounds.size.height / 2.0,
            );

            match icon {
                ControlIcon::Minus => paint_control_bar(window, center, color, 8.0, 1.5),
                ControlIcon::Plus => {
                    paint_control_bar(window, center, color, 8.0, 1.5);
                    paint_control_bar(window, center, color, 1.5, 8.0);
                }
                ControlIcon::Reset => {
                    // A small square with a dot in the middle: the viewer's
                    // "fit the drawing again" mark.
                    window.paint_quad(PaintQuad {
                        bounds: Bounds {
                            origin: point(center.x - px(3.5), center.y - px(3.5)),
                            size: size(px(7.0), px(7.0)),
                        },
                        corner_radii: Corners::all(px(0.5)),
                        background: rgba(0x00000000).into(),
                        border_widths: Edges::all(px(1.4)),
                        border_color: color.into(),
                        border_style: BorderStyle::default(),
                    });
                }
            }
        },
    )
    .w(px(18.0))
    .h(px(18.0));

    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .w(px(22.0))
        .h(px(22.0))
        .rounded_full()
        .cursor_pointer()
        .hover(|style| style.bg(rgba(CONTROL_HOVER)))
        .child(icon_element)
        .on_click(cx.listener(move |this, _event: &ClickEvent, _window, cx| {
            on_click(this, cx);
        }))
        .into_any_element()
}

fn paint_control_bar(
    window: &mut Window,
    center: Point<Pixels>,
    color: Rgba,
    width: f32,
    height: f32,
) {
    window.paint_quad(PaintQuad {
        bounds: Bounds {
            origin: point(center.x - px(width / 2.0), center.y - px(height / 2.0)),
            size: size(px(width), px(height)),
        },
        corner_radii: Corners::all(px(0.75)),
        background: color.into(),
        border_widths: Edges::all(px(0.0)),
        border_color: color.into(),
        border_style: BorderStyle::default(),
    });
}
