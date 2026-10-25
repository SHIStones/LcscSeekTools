//! The background worker behind the preview page.
//!
//! One worker is created per load. It fetches the two drawings and the OBJ,
//! prepares them, renders the first frames, and then keeps rendering the views
//! the page asks for. Rendering never runs on the UI thread, and requests are
//! coalesced so a fast drag cannot build up a queue of stale frames.

use std::sync::{Arc, mpsc};

use gpui_kit::{RenderImage, SvgRenderer};
use tokio::sync::mpsc::UnboundedSender;

use crate::lceda::{LcedaClient, PREVIEW_SYMBOL_DOC_TYPE};
use crate::preview::render::{OrbitCamera, Quality, default_camera, render_model, to_render_image};
use crate::preview::svg::{OVERSCAN, PANEL_PX, PanelView, PartIndex, SvgTemplate};
use crate::preview::{Mesh, PanelKind, parse_obj};

/// A model larger than this is refused rather than parsed and rasterized.
const MAX_OBJ_BYTES: usize = 32 * 1024 * 1024;

/// What the page asks the worker to do after the load.
pub enum PreviewCommand {
    RenderPanel {
        generation: u64,
        panel: PanelKind,
        view: PanelView,
    },
    RenderModel {
        generation: u64,
        /// Monotonic request id; the page drops frames older than the one it
        /// has already applied, which keeps a late draft from snapping the
        /// view back after the user releases the mouse.
        serial: u64,
        camera: OrbitCamera,
        quality: Quality,
    },
}

/// What the worker reports back to the page.
pub enum PreviewEvent {
    DocsReady {
        generation: u64,
        has_symbol: bool,
        has_footprint: bool,
        symbol_parts: PartIndex,
        footprint_parts: PartIndex,
        message: Option<String>,
    },
    DocsError {
        generation: u64,
        message: String,
    },
    PanelImage {
        generation: u64,
        panel: PanelKind,
        view: PanelView,
        image: Arc<RenderImage>,
    },
    PanelError {
        generation: u64,
        panel: PanelKind,
        message: String,
    },
    ModelReady {
        generation: u64,
        title: String,
        triangles: usize,
        default_camera: OrbitCamera,
    },
    ModelImage {
        generation: u64,
        serial: u64,
        camera: OrbitCamera,
        image: Arc<RenderImage>,
    },
    ModelError {
        generation: u64,
        message: String,
    },
}

/// The handle the page keeps; dropping it stops the worker.
pub struct PreviewWorker {
    commands: mpsc::Sender<PreviewCommand>,
}

impl PreviewWorker {
    pub fn spawn(generation: u64, lcsc_id: String, events: UnboundedSender<PreviewEvent>) -> Self {
        let (commands, receiver) = mpsc::channel();
        let failure_events = events.clone();
        let spawned = std::thread::Builder::new()
            .name("seex-preview".to_string())
            .spawn(move || run_worker(receiver, generation, lcsc_id, events));

        if let Err(error) = spawned {
            let _ = failure_events.send(PreviewEvent::DocsError {
                generation,
                message: format!("could not start the preview worker: {error}"),
            });
        }

        Self { commands }
    }

    pub fn send(&self, command: PreviewCommand) {
        let _ = self.commands.send(command);
    }
}

fn run_worker(
    receiver: mpsc::Receiver<PreviewCommand>,
    generation: u64,
    lcsc_id: String,
    events: UnboundedSender<PreviewEvent>,
) {
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            let _ = events.send(PreviewEvent::DocsError {
                generation,
                message: format!("could not create the preview runtime: {error}"),
            });
            return;
        }
    };

    let renderer = SvgRenderer::new(Arc::new(()));
    let client = LcedaClient::new();

    let mut symbol: Option<SvgTemplate> = None;
    let mut footprint: Option<SvgTemplate> = None;
    let mut docs_error: Option<String> = None;

    match runtime.block_on(client.download_product_svgs(&lcsc_id)) {
        Ok(drawings) => {
            for drawing in drawings {
                match SvgTemplate::parse(&drawing.svg, drawing.doc_type) {
                    Ok(template) => {
                        if drawing.doc_type == PREVIEW_SYMBOL_DOC_TYPE {
                            symbol = Some(template);
                        } else {
                            footprint = Some(template);
                        }
                    }
                    Err(error) => {
                        docs_error = Some(format!("could not read a preview drawing: {error}"));
                    }
                }
            }
        }
        Err(error) => {
            docs_error = Some(error.to_string());
        }
    }

    let has_symbol = symbol.is_some();
    let has_footprint = footprint.is_some();
    if has_symbol || has_footprint {
        let _ = events.send(PreviewEvent::DocsReady {
            generation,
            has_symbol,
            has_footprint,
            symbol_parts: symbol
                .as_ref()
                .map(SvgTemplate::part_index)
                .unwrap_or_default(),
            footprint_parts: footprint
                .as_ref()
                .map(SvgTemplate::part_index)
                .unwrap_or_default(),
            message: docs_error.clone(),
        });
    } else {
        let _ = events.send(PreviewEvent::DocsError {
            generation,
            message: docs_error
                .clone()
                .unwrap_or_else(|| "the component has no preview drawings".to_string()),
        });
    }

    if let Some(template) = &symbol {
        render_panel(
            &renderer,
            template,
            PanelKind::Symbol,
            PanelView::fitted(),
            generation,
            &events,
        );
    }
    if let Some(template) = &footprint {
        render_panel(
            &renderer,
            template,
            PanelKind::Footprint,
            PanelView::fitted(),
            generation,
            &events,
        );
    }

    let mut mesh: Option<Mesh> = None;
    match runtime.block_on(client.download_preview_obj(&lcsc_id)) {
        Ok((bytes, title)) => {
            if bytes.len() > MAX_OBJ_BYTES {
                let _ = events.send(PreviewEvent::ModelError {
                    generation,
                    message: "the 3D model is too large to preview".to_string(),
                });
            } else {
                let text = String::from_utf8_lossy(&bytes);
                match parse_obj(&text) {
                    Ok(parsed) => {
                        let camera = default_camera(&parsed);
                        let _ = events.send(PreviewEvent::ModelReady {
                            generation,
                            title,
                            triangles: parsed.triangle_count(),
                            default_camera: camera,
                        });
                        render_model_event(&parsed, 0, camera, Quality::Final, generation, &events);
                        mesh = Some(parsed);
                    }
                    Err(error) => {
                        let _ = events.send(PreviewEvent::ModelError {
                            generation,
                            message: format!("could not read the 3D model: {error}"),
                        });
                    }
                }
            }
        }
        Err(error) => {
            let _ = events.send(PreviewEvent::ModelError {
                generation,
                message: error.to_string(),
            });
        }
    }

    let mut pending_symbol: Option<PanelView> = None;
    let mut pending_footprint: Option<PanelView> = None;
    let mut pending_model: Option<(u64, OrbitCamera, Quality)> = None;

    while let Ok(command) = receiver.recv() {
        apply_command(
            command,
            generation,
            &mut pending_symbol,
            &mut pending_footprint,
            &mut pending_model,
        );
        while let Ok(command) = receiver.try_recv() {
            apply_command(
                command,
                generation,
                &mut pending_symbol,
                &mut pending_footprint,
                &mut pending_model,
            );
        }

        if let Some(view) = pending_symbol.take() {
            if let Some(template) = &symbol {
                render_panel(
                    &renderer,
                    template,
                    PanelKind::Symbol,
                    view,
                    generation,
                    &events,
                );
            }
        }
        if let Some(view) = pending_footprint.take() {
            if let Some(template) = &footprint {
                render_panel(
                    &renderer,
                    template,
                    PanelKind::Footprint,
                    view,
                    generation,
                    &events,
                );
            }
        }
        if let Some((serial, camera, quality)) = pending_model.take() {
            if let Some(mesh) = &mesh {
                render_model_event(mesh, serial, camera, quality, generation, &events);
            }
        }
    }
}

fn apply_command(
    command: PreviewCommand,
    generation: u64,
    pending_symbol: &mut Option<PanelView>,
    pending_footprint: &mut Option<PanelView>,
    pending_model: &mut Option<(u64, OrbitCamera, Quality)>,
) {
    match command {
        PreviewCommand::RenderPanel {
            generation: command_generation,
            panel,
            view,
        } => {
            if command_generation != generation {
                return;
            }
            match panel {
                PanelKind::Symbol => *pending_symbol = Some(view),
                PanelKind::Footprint => *pending_footprint = Some(view),
            }
        }
        PreviewCommand::RenderModel {
            generation: command_generation,
            serial,
            camera,
            quality,
        } => {
            if command_generation != generation {
                return;
            }
            *pending_model = Some((serial, camera, quality));
        }
    }
}

fn render_panel(
    renderer: &SvgRenderer,
    template: &SvgTemplate,
    panel: PanelKind,
    view: PanelView,
    generation: u64,
    events: &UnboundedSender<PreviewEvent>,
) {
    let svg = template.build(view, PANEL_PX * OVERSCAN);
    match renderer.render_single_frame(svg.as_bytes(), 1.0) {
        Ok(image) => {
            let _ = events.send(PreviewEvent::PanelImage {
                generation,
                panel,
                view,
                image,
            });
        }
        Err(error) => {
            let _ = events.send(PreviewEvent::PanelError {
                generation,
                panel,
                message: error.to_string(),
            });
        }
    }
}

fn render_model_event(
    mesh: &Mesh,
    serial: u64,
    camera: OrbitCamera,
    quality: Quality,
    generation: u64,
    events: &UnboundedSender<PreviewEvent>,
) {
    // Draft frames are shown blurred up to panel size for one gesture; making
    // them smaller is what keeps a drag close to the pointer.
    let panel_px = match quality {
        Quality::Draft => (PANEL_PX as u32 * 2 / 3).max(160),
        Quality::Final => PANEL_PX as u32,
    };
    match render_model(mesh, &camera, panel_px, quality) {
        Some(image) => {
            let _ = events.send(PreviewEvent::ModelImage {
                generation,
                serial,
                camera,
                image: Arc::new(to_render_image(image)),
            });
        }
        None => {
            let _ = events.send(PreviewEvent::ModelError {
                generation,
                message: "the 3D model could not be rasterized".to_string(),
            });
        }
    }
}
