//! Application state and root layout.
//!
//! The window frame is the same one the egui front end drew: a 64px top bar on
//! `surface`, a 52px status bar on `surface`, and a scrollable central panel on
//! `app_bg` with 24×18 padding. What moved is the toast: it used to float over
//! the page at the top-right and now sits inside the status bar.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{
    Arc, Mutex,
    mpsc::{self, Receiver, Sender},
};
use std::time::{Duration, Instant};

use gpui_kit::component::input::{InputEvent, InputState, TextareaState};
use gpui_kit::component::{Root, Theme as KitTheme, ThemeMode};
use gpui_kit::*;

use crate::config::{AppConfig, ExportConfig};
use crate::monitor::MonitorState;
use crate::ui::locale::{self, Lang};
use crate::ui::{components, fonts, theme};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Monitor,
    History,
    Export,
    /// The browser's own preview dialog, embedded in a WebView.
    Preview,
}

/// Every text box the pages own, created the first time a page asks for it.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum InputSlot {
    ExportPath,
    LibraryName,
    Parallel,
    LibPkgDir,
    LibPkgName,
    LibPkgPath,
}

pub enum ManualImportStatus {
    Imported(usize),
    NoIds,
}

#[derive(Clone, Copy)]
pub enum FileDialogKind {
    PickExportDir,
    PickLibPkgDir,
    PickLibPkgFile,
}

pub struct FileDialogResult {
    pub kind: FileDialogKind,
    pub path: Option<PathBuf>,
}

pub enum ToastMessage {
    Success(String),
    Error(String),
    Info(String),
}

#[derive(Default)]
pub struct ToastState {
    pub message: Option<ToastMessage>,
    pub show_until: Option<Instant>,
}

/// Where a hover hint is shown. Hints that explain a row of controls are drawn
/// under that row; the rest fall back to the status bar.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum HintArea {
    StatusBar,
    ExportToggles,
}

pub struct SeexUi {
    pub state: Arc<Mutex<MonitorState>>,
    pub page: Page,
    pub show_matched: bool,
    pub show_history: bool,
    pub clear_confirm: bool,
    last_theme_check: Instant,
    pub manual_import_text: String,
    pub manual_import_status: Option<ManualImportStatus>,
    /// The manual-import box on the Monitor page.
    pub import_input: Entity<TextareaState>,
    /// One text box per [`InputSlot`], created the first time a page asks for
    /// it so the constructor need not know every field up front.
    inputs: HashMap<InputSlot, Entity<InputState>>,
    _input_subscriptions: Vec<Subscription>,
    _subscriptions: Vec<Subscription>,
    pub file_dialog_tx: Sender<FileDialogResult>,
    pub file_dialog_rx: Receiver<FileDialogResult>,
    pub file_dialog_running: bool,
    pub file_dialog_start_time: Option<Instant>,
    /// Values a file dialog returned, waiting for a frame with a `Window` to be
    /// written into their boxes. `tick` collects the dialog's answer but cannot
    /// touch an `InputState`, which needs the window.
    pending_input_values: Vec<(InputSlot, String)>,
    pub toast_state: ToastState,
    /// What the control under the pointer does, and where to show it.
    pub hover_hint: Option<(HintArea, SharedString)>,
    config_dirty: bool,
    config_save_time: Option<Instant>,
    /// The saved Roman-script face; `None` means the platform UI face.
    pub font_latin_choice: Option<String>,
    /// The saved CJK face fallback.
    pub font_han_choice: Option<String>,
    /// The family every text run starts from.
    pub font_latin: SharedString,
    /// Consulted only for characters the Latin family cannot draw.
    pub han_fallbacks: FontFallbacks,
    /// The face used for timestamps and other monospaced text.
    pub mono_family: SharedString,
    /// Warms the embedded browser on the first imported id, so the first visit
    /// to the Preview tab can show the already-loaded dialog.
    web_preloaded: bool,
}

pub fn app_title() -> String {
    "SeEx: seek and export".to_string()
}

/// Rounds the window's corners the way Windows 11 and macOS do, by asking the
/// compositor for the rounded preference. On older Windows the request is
/// ignored, which leaves the square frame rather than failing.
#[cfg(windows)]
pub fn round_window_corners() {
    use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;

    /// `DWMWA_WINDOW_CORNER_PREFERENCE`, with `DWMWCP_ROUND` as its value.
    const CORNER_PREFERENCE: u32 = 33;
    const ROUND: u32 = 2;

    let title: Vec<u16> = app_title()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let hwnd = unsafe {
        windows_sys::Win32::UI::WindowsAndMessaging::FindWindowW(std::ptr::null(), title.as_ptr())
    };
    if hwnd.is_null() {
        return;
    }

    let mut pid = 0u32;
    unsafe {
        windows_sys::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId(hwnd, &mut pid)
    };
    if pid != std::process::id() {
        return;
    }

    let round = ROUND;
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            CORNER_PREFERENCE,
            std::ptr::addr_of!(round).cast(),
            std::mem::size_of::<u32>() as u32,
        );
    }
}

#[cfg(not(windows))]
pub fn round_window_corners() {}

/// Opens the window and keeps it alive until the user closes it.
pub fn run() {
    set_windows_app_id();

    gpui_kit::application().run(|cx| {
        gpui_kit::init(cx);

        let dark = theme::detect_dark_mode();
        theme::set_dark_mode(dark);
        KitTheme::change(
            if dark {
                ThemeMode::Dark
            } else {
                ThemeMode::Light
            },
            None,
            cx,
        );

        let font_names = cx.text_system().all_font_names();
        // The kit draws its own widgets — tooltips, text boxes — from its theme
        // font, so the saved family has to be pushed there at start-up too, not
        // only when the user picks one on the Font page.
        let saved = AppConfig::load().latin_font;
        let family: SharedString = saved
            .unwrap_or_else(|| system_font(&font_names).to_string())
            .into();
        cx.global_mut::<KitTheme>().font_family = family.clone();
        fonts::remember(fonts::ui_font(
            family,
            FontFallbacks::from_fonts(fonts::han_chain(AppConfig::load().han_font.as_deref())),
        ));

        let bounds = Bounds::new(point(px(120.0), px(80.0)), size(px(1080.0), px(900.0)));
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(1080.0), px(720.0))),
            ..Default::default()
        };

        let opened = cx.open_window(options, |window, cx| {
            window.set_window_title(&app_title());
            let view = cx.new(|cx| SeexUi::new(window, cx));
            cx.new(|cx| Root::new(view, window, cx).bg(theme::app_bg()))
        });
        if let Err(error) = opened {
            eprintln!("SeEx: could not open its window: {error}");
        } else {
            round_window_corners();
        }

        // Ask again once the window is mapped: some compositors ignore the
        // preference when it arrives with the very first frame.
        cx.spawn(async move |cx| {
            cx.background_executor()
                .timer(Duration::from_millis(800))
                .await;
            round_window_corners();
        })
        .detach();
    });
}

/// The platform's own UI face, in the order Windows itself prefers.
pub fn system_font(installed: &[String]) -> &'static str {
    [
        "Segoe UI Variable Text",
        "Segoe UI Variable Display",
        "Segoe UI Variable",
        "Segoe UI",
        "Microsoft YaHei UI",
        "MiSans",
        "Noto Sans",
        "Arial",
    ]
    .into_iter()
    .find(|name| installed.iter().any(|font| font == name))
    .unwrap_or("Segoe UI")
}

/// The monospaced counterpart, for timestamps.
pub fn mono_font(installed: &[String]) -> &'static str {
    ["Cascadia Mono", "Consolas", "JetBrains Mono", "Courier New"]
        .into_iter()
        .find(|name| installed.iter().any(|font| font == name))
        .unwrap_or_else(|| system_font(installed))
}

impl SeexUi {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let _ = window;
        let config = AppConfig::load();

        let mut initial = MonitorState::new();
        apply_config_to_state(&config, &mut initial);

        let state = Arc::new(Mutex::new(initial));
        let (file_dialog_tx, file_dialog_rx) = mpsc::channel();

        let font_names = cx.text_system().all_font_names();
        let mono_family: SharedString = mono_font(&font_names).into();
        let font_latin: SharedString = config
            .latin_font
            .clone()
            .unwrap_or_else(|| system_font(&font_names).to_string())
            .into();
        let han_fallbacks = FontFallbacks::from_fonts(fonts::han_chain(config.han_font.as_deref()));
        locale::set_lang(Lang::Zh);

        let import_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder(locale::t("Example: C2040, C42", "示例：C2040, C42"))
        });

        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(250))
                    .await;
                let alive = this.update(cx, |this, cx| {
                    this.tick(cx);
                    cx.notify();
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();

        Self {
            state,
            page: Page::Monitor,
            show_matched: true,
            show_history: true,
            clear_confirm: false,
            last_theme_check: Instant::now(),
            manual_import_text: String::new(),
            manual_import_status: None,
            import_input,
            inputs: HashMap::new(),
            _input_subscriptions: Vec::new(),
            _subscriptions: Vec::new(),
            file_dialog_tx,
            file_dialog_rx,
            file_dialog_running: false,
            file_dialog_start_time: None,
            pending_input_values: Vec::new(),
            toast_state: ToastState::default(),
            hover_hint: None,
            config_dirty: false,
            config_save_time: None,
            font_latin_choice: config.latin_font.clone(),
            font_han_choice: config.han_font.clone(),
            font_latin,
            han_fallbacks,
            mono_family,
            web_preloaded: false,
        }
    }

    /// The text box for `slot`, created on first use so each page can own its
    /// own fields without the constructor listing them all.
    pub fn input(
        &mut self,
        slot: InputSlot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        if let Some(entity) = self.inputs.get(&slot) {
            return entity.clone();
        }
        let (placeholder, value) = self.input_seed(slot);
        let entity = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(placeholder)
                .default_value(value)
        });
        let subscription = cx.subscribe_in(
            &entity,
            window,
            move |this, _input, event: &InputEvent, _window, cx| {
                if matches!(event, InputEvent::Change) {
                    this.input_changed(slot, cx);
                }
            },
        );
        self._input_subscriptions.push(subscription);
        self.inputs.insert(slot, entity.clone());
        entity
    }

    /// The current contents of `slot`'s box.
    pub fn input_value(&self, slot: InputSlot, cx: &App) -> String {
        self.inputs
            .get(&slot)
            .map(|entity| entity.read(cx).value().to_string())
            .unwrap_or_default()
    }

    fn input_seed(&self, slot: InputSlot) -> (&'static str, String) {
        let state = self.state.lock().ok();
        let field = |get: fn(&MonitorState) -> String| {
            state.as_ref().map(|state| get(state)).unwrap_or_default()
        };
        match slot {
            InputSlot::ExportPath => (
                locale::t("Export directory", "导出目录"),
                field(|state| state.export_output_path.clone()),
            ),
            InputSlot::LibraryName => (
                locale::t("Library name", "库名称"),
                field(|state| state.export_library_name.clone()),
            ),
            InputSlot::Parallel => (
                locale::t("Parallel jobs", "并行任务数"),
                field(|state| state.export_parallel.to_string()),
            ),
            InputSlot::LibPkgDir => (
                locale::t("Package folder", "存放目录"),
                field(|state| state.export_libpkg_dir.clone()),
            ),
            InputSlot::LibPkgName => (
                locale::t("Package name", "器件库名称"),
                field(|state| state.export_libpkg_name.clone()),
            ),
            InputSlot::LibPkgPath => (
                locale::t("Leave empty to create a new package", "留空则新建"),
                field(|state| state.export_libpkg_existing.clone()),
            ),
        }
    }

    /// Folds an edited box back into the state it stands for.
    fn input_changed(&mut self, slot: InputSlot, cx: &mut Context<Self>) {
        let value = self.input_value(slot, cx);
        match slot {
            InputSlot::ExportPath => {
                if let Ok(mut state) = self.state.lock() {
                    state.export_output_path = crate::monitor::normalize_path_string(&value);
                }
            }
            InputSlot::LibraryName => {
                if let Ok(mut state) = self.state.lock() {
                    state.export_library_name = value;
                }
            }
            InputSlot::Parallel => {
                if let Ok(parallel) = value.trim().parse::<usize>() {
                    if let Ok(mut state) = self.state.lock() {
                        state.set_export_parallel(parallel.clamp(1, 64));
                    }
                }
            }
            InputSlot::LibPkgDir => {
                if let Ok(mut state) = self.state.lock() {
                    state.set_export_libpkg_dir(value);
                }
            }
            InputSlot::LibPkgName => {
                if let Ok(mut state) = self.state.lock() {
                    state.set_export_libpkg_name(value);
                }
            }
            InputSlot::LibPkgPath => {
                if let Ok(mut state) = self.state.lock() {
                    state.set_export_libpkg_existing(value);
                }
            }
        }
        self.mark_config_dirty();
        cx.notify();
    }

    /// The repaint work the egui `update` did on a timer: follow the system
    /// theme, collect file-dialog answers, flush config writes, expire notices.
    fn tick(&mut self, cx: &mut Context<Self>) {
        self.poll_file_dialog();
        self.process_config_save();
        self.sync_system_theme(cx);
        if let Some(show_until) = self.toast_state.show_until {
            if Instant::now() > show_until {
                self.toast_state.message = None;
                self.toast_state.show_until = None;
            }
        }
    }

    fn sync_system_theme(&mut self, cx: &mut Context<Self>) {
        if self.last_theme_check.elapsed() < Duration::from_secs(2) {
            return;
        }
        self.last_theme_check = Instant::now();
        let dark_mode = theme::detect_dark_mode();
        if dark_mode != theme::is_dark_mode() {
            theme::set_dark_mode(dark_mode);
            KitTheme::change(
                if dark_mode {
                    ThemeMode::Dark
                } else {
                    ThemeMode::Light
                },
                None,
                cx,
            );
        }
    }

    pub fn start_file_dialog(&mut self, kind: FileDialogKind) {
        if self.file_dialog_running {
            return;
        }
        self.file_dialog_running = true;
        self.file_dialog_start_time = Some(Instant::now());
        let sender = self.file_dialog_tx.clone();
        std::thread::spawn(move || {
            let path = match kind {
                FileDialogKind::PickExportDir | FileDialogKind::PickLibPkgDir => {
                    rfd::FileDialog::new().pick_folder()
                }
                FileDialogKind::PickLibPkgFile => rfd::FileDialog::new()
                    .add_filter("Altium Library Package", &["LibPkg", "libpkg"])
                    .pick_file(),
            };
            let _ = sender.send(FileDialogResult { kind, path });
        });
    }

    fn poll_file_dialog(&mut self) {
        if let Some(start_time) = self.file_dialog_start_time {
            if start_time.elapsed() > Duration::from_secs(30) {
                self.file_dialog_running = false;
                self.file_dialog_start_time = None;
                self.show_toast_error(locale::t("File dialog timeout", "文件对话框超时"));
            }
        }

        while let Ok(result) = self.file_dialog_rx.try_recv() {
            self.file_dialog_running = false;
            self.file_dialog_start_time = None;
            if let Some(path) = result.path {
                let path = crate::monitor::normalize_path_string(&path.to_string_lossy());
                let mut updates: Vec<(InputSlot, String)> = Vec::new();
                if let Ok(mut state) = self.state.lock() {
                    match result.kind {
                        FileDialogKind::PickExportDir => {
                            state.set_export_output_path(path.clone());
                            updates.push((InputSlot::ExportPath, path));
                        }
                        FileDialogKind::PickLibPkgDir => {
                            state.set_export_libpkg_dir(path.clone());
                            state.set_export_libpkg(true);
                            updates.push((InputSlot::LibPkgDir, path));
                        }
                        FileDialogKind::PickLibPkgFile => {
                            if let Some(parent) = std::path::Path::new(&path).parent() {
                                let parent = crate::monitor::normalize_path_string(
                                    &parent.to_string_lossy(),
                                );
                                state.set_export_libpkg_dir(parent.clone());
                                updates.push((InputSlot::LibPkgDir, parent));
                            }
                            state.set_export_libpkg_existing(path.clone());
                            state.set_export_libpkg(true);
                            updates.push((InputSlot::LibPkgPath, path));
                        }
                    }
                }
                // The boxes showing these paths have to be told too: they own
                // the text the user reads, and a dialog answer is not typed into
                // them.
                self.pending_input_values.extend(updates);
                self.mark_config_dirty();
            }
        }
    }

    /// Writes values a dialog returned into the boxes that display them.
    fn apply_pending_input_values(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pending_input_values.is_empty() {
            return;
        }
        for (slot, value) in std::mem::take(&mut self.pending_input_values) {
            if let Some(input) = self.inputs.get(&slot).cloned() {
                input.update(cx, |state, cx| state.set_value(value, window, cx));
            }
        }
    }

    pub fn show_toast_success(&mut self, message: impl Into<String>) {
        self.toast_state.message = Some(ToastMessage::Success(message.into()));
        self.toast_state.show_until = Some(Instant::now() + Duration::from_secs(3));
    }

    pub fn show_toast_error(&mut self, message: impl Into<String>) {
        self.toast_state.message = Some(ToastMessage::Error(message.into()));
        self.toast_state.show_until = Some(Instant::now() + Duration::from_secs(4));
    }

    pub fn show_toast_info(&mut self, message: impl Into<String>) {
        self.toast_state.message = Some(ToastMessage::Info(message.into()));
        self.toast_state.show_until = Some(Instant::now() + Duration::from_secs(2));
    }

    pub fn mark_config_dirty(&mut self) {
        self.config_dirty = true;
        self.config_save_time = Some(Instant::now() + Duration::from_millis(500));
    }

    fn process_config_save(&mut self) {
        if !self.config_dirty {
            return;
        }
        if let Some(save_time) = self.config_save_time {
            if Instant::now() >= save_time {
                self.save_config();
                self.config_dirty = false;
                self.config_save_time = None;
            }
        }
    }

    pub fn save_config(&self) {
        if let Ok(state) = self.state.lock() {
            snapshot_config(
                &state,
                self.font_latin_choice.clone(),
                self.font_han_choice.clone(),
            )
            .save();
        }
    }

    fn top_bar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .w_full()
            .h(px(64.0))
            .px(px(14.0))
            .py(px(5.0))
            .bg(theme::surface())
            .border_b(px(1.0))
            .border_color(theme::border())
            .child(self.nav_item(Page::Monitor, locale::t("Import", "导入"), cx))
            .child(self.nav_item(Page::History, locale::t("History", "历史"), cx))
            .child(self.nav_item(Page::Export, locale::t("Export", "导出"), cx))
            .child(self.nav_item(Page::Preview, locale::t("Preview", "预览"), cx))
    }

    fn nav_item(&mut self, page: Page, label: &'static str, cx: &mut Context<Self>) -> AnyElement {
        components::top_bar_button(
            format!("nav-{page:?}"),
            116.0,
            label,
            self.page == page,
            cx.listener(move |this, _event: &ClickEvent, _window, cx| {
                this.page = page;
                cx.notify();
            }),
        )
        .into_any_element()
    }

    fn central(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.page != Page::Preview {
            crate::ui::webview::hide();
        }
        let page = match self.page {
            Page::Monitor => self.monitor_page(window, cx),
            Page::History => self.history_page(cx),
            Page::Export => self.export_page(window, cx),
            Page::Preview => self.web_preview_page(window, cx),
        };

        // A flex column, not the block default: a page that fills the space it
        // is given does it with `flex_1`, and in a block container that does
        // nothing at all — the page then grows to its content and pushes its
        // bottom, and the status bar, past the window.
        div()
            .id("central-scroll")
            .flex()
            .flex_col()
            .flex_1()
            .w_full()
            .min_h(px(0.0))
            .bg(theme::app_bg())
            .px(px(24.0))
            .py(px(18.0))
            .child(page)
    }

    fn status_bar(&self, window: &Window) -> impl IntoElement {
        let counts = self
            .state
            .lock()
            .map(|state| {
                format!(
                    "{} {} | {} {}",
                    locale::t("History:", "历史:"),
                    state.history.len(),
                    locale::t("Matched:", "匹配:"),
                    state.matched.len()
                )
            })
            .unwrap_or_default();

        // The two ends are sized to their own text, so neither can be clipped,
        // and they are kept the same width so the middle column still lands
        // exactly on the window centre. The middle then takes all the room that
        // is left, which is more than an equal third gave it.
        //
        // Sizing by a fixed third was the bug: a wider font or a narrower window
        // pushed the copyright past its column, and right-aligning then clipped
        // the start of the text — "yright (c) Ref42...".
        const PADDING: f32 = 14.0;
        const GAP: f32 = 16.0;
        // What the middle column keeps when the two ends ask for everything: the
        // notice is the point of the bar, so it never collapses to nothing.
        const MIN_MIDDLE: f32 = 160.0;
        const COPYRIGHT: &str = "Copyright (c) Ref42. All rights reserved.";
        let font_size = px(theme::scaled_font(24.0));
        let font = fonts::ui_font(self.font_latin.clone(), self.han_fallbacks.clone());
        let text_width = |text: &str| {
            let run = TextRun {
                len: text.len(),
                font: font.clone(),
                color: theme::text_color().into(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            window
                .text_system()
                .shape_line(
                    SharedString::from(text.to_string()),
                    font_size,
                    std::slice::from_ref(&run),
                    None,
                )
                .width()
                .as_f32()
        };
        // The ends share what the middle can spare, so a wide font or a narrow
        // window cannot collapse the notice away.
        let available =
            (window.viewport_size().width.as_f32() - PADDING * 2.0 - GAP * 2.0).max(0.0);
        let side = text_width(&counts)
            .max(text_width(COPYRIGHT))
            .ceil()
            .min(((available - MIN_MIDDLE) / 2.0).max(64.0))
            + 2.0;

        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(GAP))
            .w_full()
            .h(px(52.0))
            .px(px(PADDING))
            .py(px(5.0))
            .bg(theme::surface())
            .border_t(px(1.0))
            .border_color(theme::border())
            .text_size(px(theme::scaled_font(24.0)))
            .text_color(theme::text_color())
            .child(
                div()
                    .w(px(side))
                    .flex_shrink_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .child(counts),
            )
            .child(
                // Equal ends put this column on the window centre, so a notice
                // always lands in the middle of the bar.
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .overflow_hidden()
                    .child(self.status_message()),
            )
            .child(
                div()
                    .w(px(side))
                    .flex_shrink_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .text_align(TextAlign::Right)
                    .text_color(theme::muted())
                    .child(COPYRIGHT),
            )
    }

    /// Whatever the status bar is saying right now: a running notice if there is
    /// one, otherwise the hint for the control under the pointer.
    fn status_message(&self) -> AnyElement {
        let (text, accent) = match self.toast_state.message {
            Some(ToastMessage::Success(ref message)) => (message.clone(), theme::success()),
            Some(ToastMessage::Error(ref message)) => (message.clone(), theme::danger()),
            Some(ToastMessage::Info(ref message)) => (message.clone(), theme::primary()),
            None => match self.hover_hint {
                Some((HintArea::StatusBar, ref hint)) => (hint.to_string(), theme::primary()),
                _ => return div().into_any_element(),
            },
        };
        components::status_box(text, accent).into_any_element()
    }
}

impl Render for SeexUi {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.apply_pending_input_values(window, cx);

        // Warm the browser as soon as there is something to preview, so the
        // first visit to the tab shows the loaded dialog rather than a blank
        // child window.
        if !self.web_preloaded && self.page != Page::Preview {
            let latest = self
                .state
                .lock()
                .ok()
                .and_then(|state| state.latest_imported.clone());
            if let Some(id) = latest {
                self.web_preloaded = true;
                let bounds = crate::ui::pages::web_preview::preview_bounds(window);
                let _ = crate::ui::webview::preload(window, &id, bounds);
            }
        }

        div()
            .flex()
            .flex_col()
            .size_full()
            .font(fonts::ui_font(
                self.font_latin.clone(),
                self.han_fallbacks.clone(),
            ))
            .bg(theme::app_bg())
            .child(self.top_bar(cx))
            .child(self.central(window, cx))
            .child(self.status_bar(window))
    }
}

pub fn apply_config_to_state(config: &AppConfig, state: &mut MonitorState) {
    state.set_export_output_path(config.export.output_path.clone());
    state.set_export_target(config.export.target.clone());
    state.set_export_mode(config.export.mode.clone());
    state.set_export_kicad_mode(config.export.kicad_mode.clone());
    state.set_export_merge(config.export.merge);
    state.set_export_append(config.export.append);
    state.set_export_library_name(config.export.library_name.clone());
    state.set_export_parallel(config.export.parallel);
    state.set_export_continue_on_error(config.export.continue_on_error);
    state.set_export_lcsc_english(config.export.lcsc_english);
    state.set_export_force(config.export.force);
    state.set_export_libpkg(config.export.libpkg);
    if !config.export.libpkg_dir.trim().is_empty() {
        state.set_export_libpkg_dir(config.export.libpkg_dir.clone());
    }
    state.set_export_libpkg_name(config.export.libpkg_name.clone());
    state.set_export_libpkg_existing(config.export.libpkg_existing.clone());
}

pub fn snapshot_config(
    state: &MonitorState,
    latin_font: Option<String>,
    han_font: Option<String>,
) -> AppConfig {
    AppConfig {
        export: ExportConfig {
            target: state.export_target.clone(),
            output_path: state.export_output_path.clone(),
            mode: state.export_mode.clone(),
            kicad_mode: state.export_kicad_mode.clone(),
            merge: state.export_merge,
            append: state.export_append,
            library_name: state.export_library_name.clone(),
            parallel: state.export_parallel,
            continue_on_error: state.export_continue_on_error,
            lcsc_english: state.export_lcsc_english,
            force: state.export_force,
            libpkg: state.export_libpkg,
            libpkg_dir: state.export_libpkg_dir.clone(),
            libpkg_name: state.export_libpkg_name.clone(),
            libpkg_existing: state.export_libpkg_existing.clone(),
        },
        latin_font,
        han_font,
    }
}

pub fn copy_to_clipboard(text: &str) {
    if let Ok(mut clipboard) = arboard::Clipboard::new() {
        let _ = clipboard.set_text(text.to_string());
    }
}

pub fn first_line(content: &str, max_chars: usize) -> String {
    let mut line = content.lines().next().unwrap_or_default().to_string();
    if line.chars().count() > max_chars {
        line = line.chars().take(max_chars).collect::<String>() + "…";
    }
    line
}

#[cfg(windows)]
fn set_windows_app_id() {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;

    let app_id: Vec<u16> = OsStr::new("Ref42.SeEx")
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        let _ =
            windows_sys::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID(app_id.as_ptr());
    }
}

#[cfg(not(windows))]
fn set_windows_app_id() {}
