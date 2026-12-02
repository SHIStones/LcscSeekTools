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
use gpui_kit::component::{Icon, IconName, Root, Theme as KitTheme, ThemeMode};
use gpui_kit::*;

use crate::config::{AppConfig, ExportConfig, QuickConfig, SymbolConfig};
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
    /// Schematic symbol visual settings.
    SymbolSettings,
    Settings,
}

/// Which theme the window should wear. `Auto` defers to the system.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ThemePref {
    Auto,
    Light,
    Dark,
}

impl ThemePref {
    pub fn from_config(value: &str) -> Self {
        match value {
            "light" => ThemePref::Light,
            "dark" => ThemePref::Dark,
            _ => ThemePref::Auto,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            ThemePref::Auto => "auto",
            ThemePref::Light => "light",
            ThemePref::Dark => "dark",
        }
    }

    /// The theme this preference resolves to right now.
    pub fn resolve(self) -> bool {
        match self {
            ThemePref::Light => false,
            ThemePref::Dark => true,
            ThemePref::Auto => theme::detect_dark_mode(),
        }
    }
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

pub struct LcscSeekToolsUi {
    pub state: Arc<Mutex<MonitorState>>,
    pub page: Page,
    /// Whether the navigation rail is narrowed to its icons.
    pub nav_collapsed: bool,
    /// Whether the window is kept above other applications.
    pub pinned: bool,
    pub theme_pref: ThemePref,
    /// Settings for the desktop quick widget, mirrored into its own thread.
    pub quick: QuickConfig,
    /// Schematic-symbol visual settings for Altium exports.
    pub symbol: SymbolConfig,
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
    "LcscSeekTools: seek and export".to_string()
}

// The pin glyphs are not part of the hundred icons the component library ships
// by default, so they are bundled here and merged over that set.
gpui_kit::assets::icon_assets!(LcscSeekToolsIcons, [Pin, PinOff]);

/// The product mark, shared with the window icon that `build.rs` embeds.
///
/// Drawn from the vector rather than the PNG: GPUI paints an SVG in a single
/// colour, which turns this two-tone mark into a clean monochrome glyph — the
/// look the title bar wants — and it stays crisp at any size.
const LOGO_SVG: &[u8] = include_bytes!("../../assets/icons/lcscseektools.svg");

struct AppAssets;

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> Result<Option<std::borrow::Cow<'static, [u8]>>> {
        if let Some(bytes) = LcscSeekToolsIcons.load(path)? {
            return Ok(Some(bytes));
        }
        gpui_kit::assets::Assets.load(path)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut paths = gpui_kit::assets::Assets.list(path)?;
        paths.extend(LcscSeekToolsIcons.list(path)?);
        paths.sort();
        paths.dedup();
        Ok(paths)
    }
}

/// Which page the window opens on. Debug builds honour `LCSCSEEKTOOLS_PAGE` so a page
/// can be inspected without clicking through the rail; release builds always
/// start on the search page.
fn start_page() -> Page {
    if cfg!(debug_assertions) {
        if let Ok(value) = std::env::var("LCSCSEEKTOOLS_PAGE") {
            return match value.as_str() {
                "export" => Page::Export,
                "preview" => Page::Preview,
                "history" => Page::History,
                "settings" => Page::Settings,
                "symbols" => Page::SymbolSettings,
                _ => Page::Monitor,
            };
        }
    }
    Page::Monitor
}

/// Paints the native caption bar dark when the app is dark.
///
/// The window keeps its system frame — a self-drawn title bar would have to
/// reimplement dragging, snapping and the caption buttons — so without this the
/// one light strip left in dark mode is the strip the OS owns.
#[cfg(windows)]
pub fn apply_dark_titlebar(dark: bool) {
    use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;

    /// `DWMWA_USE_IMMERSIVE_DARK_MODE` on Windows 10 2004 and later.
    const USE_IMMERSIVE_DARK_MODE: u32 = 20;
    /// Windows 11 paints the caption from these two; on Windows 10 the calls
    /// fail and the immersive flag alone decides the frame.
    const CAPTION_COLOR: u32 = 35;
    const TEXT_COLOR: u32 = 36;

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

    // COLORREF is 0x00BBGGRR, not RGB.
    let (caption, text): (u32, u32) = if dark {
        (0x0014_1414, 0x00E6_E6E6)
    } else {
        (0x00FF_FFFF, 0x001F_1F1F)
    };

    let immersive: i32 = if dark { 1 } else { 0 };
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            USE_IMMERSIVE_DARK_MODE,
            std::ptr::addr_of!(immersive).cast(),
            std::mem::size_of::<i32>() as u32,
        );
        DwmSetWindowAttribute(
            hwnd,
            CAPTION_COLOR,
            std::ptr::addr_of!(caption).cast(),
            std::mem::size_of::<u32>() as u32,
        );
        DwmSetWindowAttribute(
            hwnd,
            TEXT_COLOR,
            std::ptr::addr_of!(text).cast(),
            std::mem::size_of::<u32>() as u32,
        );
    }
}

#[cfg(not(windows))]
pub fn apply_dark_titlebar(_dark: bool) {}

/// Pins the window above every other application, or lets it fall back.
#[cfg(windows)]
pub fn apply_always_on_top(pinned: bool) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FindWindowW, GetWindowThreadProcessId, HWND_NOTOPMOST, HWND_TOPMOST, SWP_NOACTIVATE,
        SWP_NOMOVE, SWP_NOSIZE, SetWindowPos,
    };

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

    let insert_after = if pinned { HWND_TOPMOST } else { HWND_NOTOPMOST };
    unsafe {
        SetWindowPos(
            hwnd,
            insert_after,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
}

#[cfg(not(windows))]
pub fn apply_always_on_top(_pinned: bool) {}

/// The raw handle of a GPUI window, for the Win32 calls that need one.
#[cfg(windows)]
fn window_hwnd(window: &Window) -> Option<isize> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    let handle = HasWindowHandle::window_handle(window).ok()?;
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        return None;
    };
    Some(handle.hwnd.get())
}

#[cfg(not(windows))]
fn window_hwnd(_window: &Window) -> Option<isize> {
    None
}

/// Hides the window without closing it: the process keeps running behind the
/// tray icon.
#[cfg(windows)]
fn hide_window(window: &Window) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SW_HIDE, ShowWindow};

    if let Some(hwnd) = window_hwnd(window) {
        unsafe {
            ShowWindow(hwnd as _, SW_HIDE);
        }
    }
}

#[cfg(not(windows))]
fn hide_window(_window: &Window) {}

/// Whether the main window is on screen. A hidden window is what puts the quick
/// panel up; a merely minimised one does not.
#[cfg(windows)]
fn main_window_visible() -> bool {
    let title: Vec<u16> = app_title()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let hwnd = unsafe {
        windows_sys::Win32::UI::WindowsAndMessaging::FindWindowW(std::ptr::null(), title.as_ptr())
    };
    !hwnd.is_null()
        && unsafe { windows_sys::Win32::UI::WindowsAndMessaging::IsWindowVisible(hwnd) != 0 }
}

#[cfg(not(windows))]
fn main_window_visible() -> bool {
    true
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

    // The navigation rail and the card headers draw Lucide icons, and an SVG
    // path only resolves against a registered asset source. Without this the
    // icons render as nothing at all — no error, just gaps.
    gpui_kit::application().with_assets(AppAssets).run(|cx| {
        gpui_kit::init(cx);

        let startup_config = AppConfig::load();
        let dark = ThemePref::from_config(&startup_config.theme).resolve();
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
            let view = cx.new(|cx| LcscSeekToolsUi::new(window, cx));
            cx.new(|cx| Root::new(view, window, cx).bg(theme::app_bg()))
        });
        if let Err(error) = opened {
            eprintln!("LcscSeekTools: could not open its window: {error}");
        } else {
            round_window_corners();
            apply_dark_titlebar(theme::is_dark_mode());
        }

        // Ask again once the window is mapped: some compositors ignore the
        // preference when it arrives with the very first frame.
        cx.spawn(async move |cx| {
            cx.background_executor()
                .timer(Duration::from_millis(800))
                .await;
            round_window_corners();
            apply_dark_titlebar(theme::is_dark_mode());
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

impl LcscSeekToolsUi {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        // Closing hides the window behind the tray, or quits outright — the
        // choice lives in the quick-widget settings and is mirrored into that
        // thread, which this 'static closure can read.
        window.on_window_should_close(cx, |window, _cx| {
            if crate::ui::quick::quit_requested() || !crate::ui::quick::close_to_tray() {
                return true;
            }
            hide_window(window);
            false
        });

        let config = AppConfig::load();

        let mut initial = MonitorState::new();
        apply_config_to_state(&config, &mut initial);

        let state = Arc::new(Mutex::new(initial));
        let (file_dialog_tx, file_dialog_rx) = mpsc::channel();
        crate::ui::quick::init(Arc::clone(&state), window_hwnd(window).unwrap_or(0));
        crate::ui::quick::apply_config(config.quick.clone());

        // Debug builds can seed the queue so a page can be inspected without
        // typing into the import box first.
        if cfg!(debug_assertions) {
            if let Ok(seed) = std::env::var("LCSCSEEKTOOLS_IMPORT") {
                if let Ok(mut state) = state.lock() {
                    state.import_text(seed);
                }
            }
        }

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
            page: start_page(),
            nav_collapsed: false,
            pinned: false,
            theme_pref: ThemePref::from_config(&config.theme),
            quick: config.quick.clone(),
            symbol: config.symbol.clone(),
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
        self.sync_quick_panel();
        if let Some(show_until) = self.toast_state.show_until {
            if Instant::now() > show_until {
                self.toast_state.message = None;
                self.toast_state.show_until = None;
            }
        }
    }

    /// The desktop quick panel stands in for the window while it is hidden, and
    /// goes away as soon as it is back.
    fn sync_quick_panel(&mut self) {
        if main_window_visible() {
            crate::ui::quick::hide();
        } else {
            // The preview tab hosts a native browser window of its own; it does
            // not disappear with the GPUI window, so it has to be put away by
            // hand or it is left floating on the desktop.
            crate::ui::webview::hide();
            crate::ui::quick::show();
        }
    }

    fn sync_system_theme(&mut self, cx: &mut Context<Self>) {
        if self.last_theme_check.elapsed() < Duration::from_secs(2) {
            return;
        }
        self.last_theme_check = Instant::now();
        let dark_mode = self.theme_pref.resolve();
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
            apply_dark_titlebar(dark_mode);
        }
    }

    /// Switches the palette and remembers the choice.
    pub fn set_theme_pref(&mut self, pref: ThemePref, cx: &mut Context<Self>) {
        self.theme_pref = pref;
        self.mark_config_dirty();
        let dark_mode = pref.resolve();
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
            apply_dark_titlebar(dark_mode);
        }
        cx.notify();
    }

    /// Applies a quick-widget setting at once and queues a config save.
    pub fn set_quick_config(&mut self, quick: QuickConfig, cx: &mut Context<Self>) {
        self.quick = quick.clone();
        crate::ui::quick::apply_config(quick);
        self.mark_config_dirty();
        cx.notify();
    }

    /// Applies a symbol-setting change and queues a config save. The state copy
    /// is what export requests read, so it has to stay in sync immediately.
    pub fn set_symbol_config(&mut self, symbol: SymbolConfig, cx: &mut Context<Self>) {
        self.symbol = symbol.clone();
        if let Ok(mut state) = self.state.lock() {
            state.symbol = symbol;
        }
        self.mark_config_dirty();
        cx.notify();
    }

    pub fn toggle_nav(&mut self, cx: &mut Context<Self>) {
        self.nav_collapsed = !self.nav_collapsed;
        cx.notify();
    }

    /// Keeps the window above other applications, or releases it.
    pub fn toggle_pin(&mut self, cx: &mut Context<Self>) {
        self.pinned = !self.pinned;
        apply_always_on_top(self.pinned);
        let message = if self.pinned {
            locale::t("Window pinned on top", "窗口已置顶")
        } else {
            locale::t("Window no longer pinned", "已取消置顶")
        };
        self.show_toast_info(message);
        cx.notify();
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
                self.theme_pref,
                self.quick.clone(),
                self.symbol.clone(),
            )
            .save();
        }
    }

    /// The 44px bar across the top: the mark, the product name, and the one
    /// control that belongs on every page — the theme switch.
    fn title_bar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let icon = if theme::is_dark_mode() {
            IconName::Sun
        } else {
            IconName::Moon
        };

        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(9.0))
            .w_full()
            .h(px(44.0))
            .px(px(14.0))
            .bg(theme::surface())
            .border_b(px(1.0))
            .border_color(theme::subtle_border())
            .child(
                Icon::default()
                    .data(LOGO_SVG)
                    .w(px(22.0))
                    .h(px(22.0))
                    .text_color(theme::text_color())
                    .flex_shrink_0(),
            )
            .child(
                div()
                    .text_size(px(14.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme::text_color())
                    .child("LcscSeekTools"),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .h(px(17.0))
                    .px(px(5.0))
                    .rounded(px(4.0))
                    .border(px(1.0))
                    .border_color(theme::subtle_border())
                    .text_size(px(11.0))
                    .text_color(theme::text_tertiary())
                    .child(env!("CARGO_PKG_VERSION")),
            )
            .child(div().flex_1())
            .child(components::toggle_icon_button(
                "pin-toggle",
                if self.pinned {
                    gpui_kit::assets::IconName::Pin
                } else {
                    gpui_kit::assets::IconName::PinOff
                },
                self.pinned,
                cx.listener(|this, _event: &ClickEvent, _window, cx| {
                    this.toggle_pin(cx);
                }),
            ))
            .child(components::icon_button(
                "theme-toggle",
                icon,
                cx.listener(|this, _event: &ClickEvent, _window, cx| {
                    let next = if theme::is_dark_mode() {
                        ThemePref::Light
                    } else {
                        ThemePref::Dark
                    };
                    this.set_theme_pref(next, cx);
                }),
            ))
    }

    /// The navigation rail: search hint, the pages, and the collapse toggle.
    fn sider(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let collapsed = self.nav_collapsed;
        let pending = self
            .state
            .lock()
            .map(|state| state.matched.len())
            .unwrap_or(0);

        let mut rail = div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .h_full()
            .w(px(if collapsed { 56.0 } else { 232.0 }))
            .bg(theme::sider())
            .border_r(px(1.0))
            .border_color(theme::sider_border())
            .px(px(8.0))
            .py(px(8.0));

        rail = rail
            .child(nav_group_label(locale::t("Core", "核心功能"), collapsed))
            .child(self.nav_button(
                Page::Monitor,
                IconName::Search,
                locale::t("Components", "搜索元件"),
                None,
                cx,
            ))
            .child(self.nav_button(
                Page::SymbolSettings,
                IconName::Cpu,
                locale::t("Symbol settings", "符号设置"),
                None,
                cx,
            ))
            .child(self.nav_button(
                Page::Export,
                IconName::FolderOpen,
                locale::t("Library export", "库导出"),
                (pending > 0).then_some(pending),
                cx,
            ))
            .child(self.nav_button(
                Page::Preview,
                IconName::FileText,
                locale::t("Preview", "器件预览"),
                None,
                cx,
            ))
            .child(nav_group_label(locale::t("Records", "记录"), collapsed))
            .child(self.nav_button(
                Page::History,
                IconName::Calendar,
                locale::t("History", "历史记录"),
                None,
                cx,
            ))
            .child(nav_group_label(locale::t("Preferences", "偏好"), collapsed))
            .child(self.nav_button(
                Page::Settings,
                IconName::Settings,
                locale::t("Settings", "设置"),
                None,
                cx,
            ))
            .child(div().flex_1())
            .child({
                let mut button = div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(10.0))
                    .h(px(32.0))
                    .w_full()
                    .rounded(px(theme::RADIUS_SM))
                    .cursor_pointer()
                    .text_size(px(12.5))
                    .text_color(theme::text_tertiary())
                    .hover(|style| style.bg(theme::nav_hover_bg()))
                    .id("nav-collapse")
                    .child(
                        Icon::new(if collapsed {
                            IconName::PanelLeftOpen
                        } else {
                            IconName::PanelLeftClose
                        })
                        .w(px(15.0))
                        .h(px(15.0))
                        .text_color(theme::text_tertiary()),
                    );

                if collapsed {
                    button = button.justify_center();
                } else {
                    button = button.px(px(10.0)).child(locale::t("Collapse", "收起侧栏"));
                }

                button.on_click(cx.listener(|this, _event: &ClickEvent, _window, cx| {
                    this.toggle_nav(cx);
                }))
            });

        rail
    }

    fn nav_button(
        &mut self,
        page: Page,
        icon: IconName,
        label: &'static str,
        badge: Option<usize>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        components::nav_button(
            format!("nav-{page:?}"),
            icon,
            label,
            self.page == page,
            self.nav_collapsed,
            badge,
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
            Page::SymbolSettings => self.symbol_settings_page(cx),
            Page::Settings => self.settings_page(cx),
        };

        // A flex column, not the block default: a page that fills the space it
        // is given does it with `flex_1`, and in a block container that does
        // nothing at all — the page then grows to its content and pushes its
        // bottom, and the toast, past the window.
        div()
            .id("central-scroll")
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.0))
            .min_h(px(0.0))
            .overflow_y_scroll()
            .bg(theme::app_bg())
            .child(
                div()
                    .flex()
                    .flex_col()
                    .w_full()
                    .px(px(theme::SPACE_6))
                    .py(px(22.0))
                    .child(page),
            )
    }

    /// The floating layer in the bottom-right corner: a running notice if there
    /// is one, otherwise the hint for the control under the pointer.
    ///
    /// It replaces the old status bar. A desktop tool does not need a permanent
    /// 52px strip to say nothing, and the toast can sit over the page without
    /// covering anything that matters.
    fn overlay(&self) -> impl IntoElement {
        let message = match self.toast_state.message {
            Some(ToastMessage::Success(ref message)) => Some((message.clone(), theme::success())),
            Some(ToastMessage::Error(ref message)) => Some((message.clone(), theme::danger())),
            Some(ToastMessage::Info(ref message)) => Some((message.clone(), theme::primary())),
            None => match self.hover_hint {
                Some((HintArea::StatusBar, ref hint)) => Some((hint.to_string(), theme::primary())),
                _ => None,
            },
        };

        let mut layer = div()
            .absolute()
            .right(px(theme::SPACE_6))
            .bottom(px(theme::SPACE_6))
            .flex()
            .flex_col()
            .items_end();

        if let Some((text, accent)) = message {
            layer = layer.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(theme::SPACE_2))
                    .h(px(38.0))
                    .px(px(14.0))
                    .rounded(px(theme::RADIUS_MD))
                    .bg(theme::surface())
                    .border(px(1.0))
                    .border_color(theme::subtle_border())
                    .shadow(theme::overlay_shadow())
                    .child(div().size(px(6.0)).rounded_full().bg(accent))
                    .child(
                        div()
                            .text_size(px(theme::FONT_LABEL))
                            .text_color(theme::text_color())
                            .child(text),
                    ),
            );
        }

        layer
    }
}

impl Render for LcscSeekToolsUi {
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
                let bounds =
                    crate::ui::pages::web_preview::preview_bounds(window, self.nav_collapsed);
                let _ = crate::ui::webview::preload(window, &id, bounds);
            }
        }

        div()
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .font(fonts::ui_font(
                self.font_latin.clone(),
                self.han_fallbacks.clone(),
            ))
            .bg(theme::app_bg())
            .child(self.title_bar(cx))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .min_h(px(0.0))
                    .child(self.sider(cx))
                    .child(self.central(window, cx)),
            )
            .child(self.overlay())
    }
}

/// A section label in the rail. Collapsed, it becomes the hairline that keeps
/// the groups apart without spending a row on a word.
fn nav_group_label(label: &'static str, collapsed: bool) -> AnyElement {
    if collapsed {
        div()
            .h(px(1.0))
            .w_full()
            .my(px(6.0))
            .bg(theme::sider_border())
            .into_any_element()
    } else {
        div()
            .px(px(10.0))
            .pt(px(10.0))
            .pb(px(6.0))
            .text_size(px(11.0))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(theme::text_tertiary())
            .child(label)
            .into_any_element()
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
    state.symbol = config.symbol.clone();
}

pub fn snapshot_config(
    state: &MonitorState,
    latin_font: Option<String>,
    han_font: Option<String>,
    theme_pref: ThemePref,
    quick: QuickConfig,
    symbol: SymbolConfig,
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
        theme: theme_pref.as_str().to_string(),
        quick,
        symbol,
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

    let app_id: Vec<u16> = OsStr::new("Ref42.LcscSeekTools")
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
