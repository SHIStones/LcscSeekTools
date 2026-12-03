//! The desktop quick panel: a small always-on-top widget that appears once the
//! main window is closed, so one part number can be exported without bringing
//! the app back up.
//!
//! There are two hosts, both created up front on the same thread:
//!
//! * `LcscSeekTools Quick Icon` — the collapsed widget. A `WS_EX_LAYERED` window with no
//!   child windows; `UpdateLayeredWindow` supplies a hand-painted card, icon and
//!   light shadow (see `quick_icon.rs`). This is Snow Shot's
//!   `WA_TranslucentBackground` recipe: the window manager sees per-pixel alpha
//!   rather than an opaque rectangle, so it does not draw its wide popup shadow.
//! * `LcscSeekTools Quick` — the expanded input bar, an ordinary popup holding a wry
//!   WebView2 child window. It is only shown while the user is typing.
//!
//! Making the WebView's own host layered does not work: LWA_COLORKEY punches
//! holes that swallow WebView2 mouse input, and a constant-alpha layered window
//! is still treated as an opaque rectangle by DWM.
//!
//! The same thread owns the notification-area icon: left click brings the main
//! window back, right click offers 显示主窗口 / 退出.

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicIsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use crate::config::{CloseAction, QuickConfig};
use crate::exporter::ExportRequest;
use crate::monitor::MonitorState;

pub const PANEL_W: i32 = 48;
pub const PANEL_H: i32 = 48;
pub const EXPANDED_W: i32 = 320;
/// Transparent margin reserved around the card for its painted shadow.
pub const PAD: i32 = 12;
const MARGIN: i32 = 24;

const CLASS_NAME: &str = "LcscSeekToolsQuickPanel";
const WINDOW_TITLE: &str = "LcscSeekTools Quick";
const ICON_TITLE: &str = "LcscSeekTools Quick Icon";

const WM_TRAY: u32 = 0x8000 + 1; // WM_APP + 1
const TRAY_ID: u32 = 1;
const MENU_SHOW: usize = 1001;
const MENU_QUIT: usize = 1002;
const WM_COMMAND: u32 = 0x0111;
const WM_CLOSE: u32 = 0x0010;
/// Asking DefWindowProc to handle a caption press hands the move to the window
/// manager: it pumps its own modal loop and moves the window in lockstep with
/// the pointer, without any WebView event or IPC in the path.
const WM_NCLBUTTONDOWN: u32 = 0x00A1;
const HTCAPTION: usize = 2;

enum Command {
    Show,
    Hide,
    /// Widen or narrow the panel. The WebView is a child window of its own and
    /// does not follow the host's size, so it has to be told separately.
    Expand,
    Collapse,
    /// Export this part number with the current settings.
    Export(String),
    /// Settings changed: resize, repaint and re-evaluate visibility.
    Config,
}

/// Mirrors of the settings, readable from the panel thread and the main
/// window's close handler without locking anything.
static CFG_ENABLED: AtomicBool = AtomicBool::new(true);
static CFG_ICON_VISIBLE: AtomicBool = AtomicBool::new(true);
static CFG_CLOSE_TRAY: AtomicBool = AtomicBool::new(true);
/// Card edge in CSS pixels (36 / 48 / 60).
static CFG_CARD_CSS: AtomicI32 = AtomicI32::new(48);
/// Opacity in percent.
static CFG_OPACITY: AtomicI32 = AtomicI32::new(100);

static CHANNEL: OnceLock<Sender<Command>> = OnceLock::new();
static STATE: OnceLock<Arc<Mutex<MonitorState>>> = OnceLock::new();
/// The main window, so the tray can bring it back and ask it to quit.
static MAIN: AtomicIsize = AtomicIsize::new(0);
/// Set when the tray's 退出 is chosen; the close handler reads it to let the
/// window actually go.
static QUIT: AtomicBool = AtomicBool::new(false);
/// The per-pixel-alpha collapsed window. Its WndProc needs to recognise itself
/// because both hosts share a window class and message loop.
static ICON_HOST: AtomicIsize = AtomicIsize::new(0);
/// 0 = no feedback, 1 = success, -1 = failure; drawn as a dot on the icon.
static FEEDBACK: AtomicI32 = AtomicI32::new(0);
/// Whether the desktop widget should be on screen at all (the main window is
/// hidden). Both hosts share this so a state switch cannot show a hidden panel.
static SHOWN: AtomicBool = AtomicBool::new(false);
/// Where the panel sits. Zero means "not placed yet", which puts it at the
/// bottom-right of the work area.
static PANEL_RIGHT: AtomicI32 = AtomicI32::new(0);
static PANEL_TOP: AtomicI32 = AtomicI32::new(0);
/// Where the window was when the caption drag began. Comparing it with the
/// position afterwards tells a click (open the input) from a drag (move only).
static DRAG_ORIGIN_X: AtomicI32 = AtomicI32::new(0);
static DRAG_ORIGIN_Y: AtomicI32 = AtomicI32::new(0);
/// Set by the window procedure when the caption drag ends without moving.
static CLICK_PENDING: AtomicBool = AtomicBool::new(false);
static EXPANDED: AtomicBool = AtomicBool::new(false);

/// Edge of the layered collapsed window in CSS pixels for the current setting.
fn icon_window_css() -> i32 {
    CFG_CARD_CSS.load(Ordering::SeqCst) + PAD * 2
}

/// Pushes a settings change into the panel thread and makes it visible to the
/// main window's close handler immediately.
pub fn apply_config(config: QuickConfig) {
    CFG_ENABLED.store(config.enabled, Ordering::SeqCst);
    CFG_ICON_VISIBLE.store(config.icon_visible, Ordering::SeqCst);
    CFG_CLOSE_TRAY.store(config.close_action == CloseAction::Tray, Ordering::SeqCst);
    CFG_CARD_CSS.store(config.icon_size.card_css(), Ordering::SeqCst);
    CFG_OPACITY.store(config.opacity as i32, Ordering::SeqCst);
    send(Command::Config);
}

/// Whether the window's × should hide to the tray rather than quit. Disabling
/// the widget also disables tray residency — there would be nothing to return to.
pub fn close_to_tray() -> bool {
    CFG_ENABLED.load(Ordering::SeqCst) && CFG_CLOSE_TRAY.load(Ordering::SeqCst)
}

/// The panel is laid out in CSS pixels inside the WebView, which the browser
/// scales by the monitor DPI. The window therefore has to be sized in device
/// pixels, or only the top-left corner of the page is visible.
#[derive(Clone, Copy)]
struct Metrics {
    scale: f32,
}

impl Metrics {
    fn panel(self) -> (i32, i32) {
        (
            (PANEL_W as f32 * self.scale).round() as i32,
            (PANEL_H as f32 * self.scale).round() as i32,
        )
    }

    fn expanded(self) -> i32 {
        (EXPANDED_W as f32 * self.scale).round() as i32
    }

    fn margin(self) -> i32 {
        (MARGIN as f32 * self.scale).round() as i32
    }
}

/// Starts the panel thread and remembers what it exports with. Call once, from
/// the main window's constructor.
pub fn init(state: Arc<Mutex<MonitorState>>, main_window: isize) {
    let _ = STATE.set(state);
    MAIN.store(main_window, Ordering::SeqCst);
    send(Command::Hide);
}

pub fn show() {
    send(Command::Show);
}

pub fn hide() {
    send(Command::Hide);
}

/// Whether the tray has asked the app to exit.
pub fn quit_requested() -> bool {
    QUIT.load(Ordering::SeqCst)
}

fn send(command: Command) {
    let sender = CHANNEL.get_or_init(|| {
        let (tx, rx) = channel();
        thread::spawn(move || run(rx));
        tx
    });
    let _ = sender.send(command);
}

// ------------------------------------------------------------------- thread

#[cfg(windows)]
fn run(receiver: Receiver<Command>) {
    use windows_sys::Win32::Graphics::Gdi::{COLOR_WINDOW, HBRUSH};
    use windows_sys::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, RegisterClassW, SW_HIDE,
        SW_SHOWNOACTIVATE, ShowWindow, TranslateMessage, WNDCLASSW, WS_EX_LAYERED,
        WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
    };

    unsafe {
        let _ = CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
    }

    let class_name = utf16(CLASS_NAME);
    let title = utf16(WINDOW_TITLE);
    let icon_title = utf16(ICON_TITLE);
    let instance = unsafe { GetModuleHandleW(std::ptr::null()) };
    if instance.is_null() {
        return;
    }

    let mut class = unsafe { std::mem::zeroed::<WNDCLASSW>() };
    class.lpfnWndProc = Some(window_proc);
    class.hInstance = instance;
    class.hbrBackground = (COLOR_WINDOW + 1) as HBRUSH;
    class.lpszClassName = class_name.as_ptr();
    unsafe {
        RegisterClassW(&class);
    }

    let metrics = Metrics {
        scale: system_scale(),
    };
    let (panel_w, panel_h) = metrics.panel();
    // Work in absolute card coordinates from here on; zero means "not placed
    // yet" and would otherwise make the two windows disagree about the anchor.
    if PANEL_RIGHT.load(Ordering::SeqCst) == 0 {
        let (x, y) = panel_origin(metrics, panel_w);
        PANEL_RIGHT.store(x + panel_w, Ordering::SeqCst);
        PANEL_TOP.store(y, Ordering::SeqCst);
    }
    let (x, y) = (
        PANEL_RIGHT.load(Ordering::SeqCst) - panel_w,
        PANEL_TOP.load(Ordering::SeqCst),
    );

    // The expanded window: an ordinary popup holding the WebView2 input field.
    // The opacity setting applies only to the collapsed icon: WebView2 renders
    // through DirectComposition, so a parent window's LWA_ALPHA has no effect
    // on it, and a semi-transparent input field would only hurt legibility.
    let host = unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            class_name.as_ptr(),
            title.as_ptr(),
            WS_POPUP,
            x,
            y,
            panel_w,
            panel_h,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            instance,
            std::ptr::null_mut(),
        )
    };
    if host.is_null() {
        return;
    }

    // The collapsed window: per-pixel alpha, no child windows at all. The card
    // and its light shadow are painted into the bitmap, so DWM has no opaque
    // rectangle to draw its wide popup shadow around.
    let icon_size = (icon_window_css() as f32 * metrics.scale).round() as i32;
    let pad = (PAD as f32 * metrics.scale).round() as i32;
    let icon_x = PANEL_RIGHT.load(Ordering::SeqCst) + pad - icon_size;
    let icon_y = PANEL_TOP.load(Ordering::SeqCst) - pad;
    let icon_host = unsafe {
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            class_name.as_ptr(),
            icon_title.as_ptr(),
            WS_POPUP,
            icon_x,
            icon_y,
            icon_size,
            icon_size,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            instance,
            std::ptr::null_mut(),
        )
    };
    if icon_host.is_null() {
        return;
    }
    ICON_HOST.store(icon_host as isize, Ordering::SeqCst);
    redraw_icon(icon_host);

    let (ipc_tx, ipc_rx) = channel::<Command>();
    let webview = build_webview(host, ipc_tx);
    round_corners(host);
    if CFG_ENABLED.load(Ordering::SeqCst) {
        add_tray_icon(icon_host);
    }

    // One place decides which host is on screen. Rust owns the expanded state:
    // the system owns the pointer during a drag, so the collapsed window has to
    // tell a click from a drag by comparing its position afterwards.
    let apply_panel_state = |expanded: bool, webview: Option<&wry::WebView>| {
        EXPANDED.store(expanded, Ordering::SeqCst);
        if expanded {
            let metrics = Metrics {
                scale: scale_for(host),
            };
            let (_, panel_h) = metrics.panel();
            let width = metrics.expanded();
            let (x, y) = panel_origin(metrics, width);
            unsafe {
                SetWindowPos(host, HWND_TOPMOST, x, y, width, panel_h, SWP_NOACTIVATE);
            }
            if let Some(webview) = webview {
                let _ = webview.set_bounds(wry_rect(width, panel_h));
                let _ = webview.evaluate_script(
                    "window.lcscseektoolsExpanded && window.lcscseektoolsExpanded(true)",
                );
            }
        } else {
            place_icon(icon_host);
            redraw_icon(icon_host);
        }
        let visible = SHOWN.load(Ordering::SeqCst) && CFG_ENABLED.load(Ordering::SeqCst);
        unsafe {
            ShowWindow(
                host,
                if expanded && visible {
                    SW_SHOWNOACTIVATE
                } else {
                    SW_HIDE
                },
            );
            ShowWindow(
                icon_host,
                if !expanded && visible && CFG_ICON_VISIBLE.load(Ordering::SeqCst) {
                    SW_SHOWNOACTIVATE
                } else {
                    SW_HIDE
                },
            );
        }
    };

    let mut feedback_until: Option<Instant> = None;
    apply_panel_state(false, webview.as_ref());
    loop {
        if CLICK_PENDING.swap(false, Ordering::SeqCst) {
            apply_panel_state(!EXPANDED.load(Ordering::SeqCst), webview.as_ref());
        }
        if let Some(until) = feedback_until {
            if Instant::now() > until {
                FEEDBACK.store(0, Ordering::SeqCst);
                redraw_icon(icon_host);
                feedback_until = None;
            }
        }

        while let Ok(command) = ipc_rx.try_recv() {
            match command {
                Command::Expand => apply_panel_state(true, webview.as_ref()),
                Command::Collapse => apply_panel_state(false, webview.as_ref()),
                Command::Export(id) => {
                    let ok = run_export(&id);
                    FEEDBACK.store(if ok { 1 } else { -1 }, Ordering::SeqCst);
                    feedback_until = Some(Instant::now() + Duration::from_millis(2200));
                    redraw_icon(icon_host);
                    if let Some(webview) = webview.as_ref() {
                        let _ = webview.evaluate_script(&format!(
                            "window.lcscseektoolsResult && window.lcscseektoolsResult({})",
                            if ok { "true" } else { "false" }
                        ));
                    }
                }
                _ => {}
            }
        }

        while let Ok(command) = receiver.try_recv() {
            match command {
                Command::Expand => apply_panel_state(true, webview.as_ref()),
                Command::Collapse => apply_panel_state(false, webview.as_ref()),
                Command::Config => {
                    let enabled = CFG_ENABLED.load(Ordering::SeqCst);
                    if enabled {
                        add_tray_icon(icon_host);
                    } else {
                        remove_tray_icon(icon_host);
                        EXPANDED.store(false, Ordering::SeqCst);
                    }
                    // A new size means a new window rect and a freshly painted
                    // bitmap; opacity is baked into that same bitmap.
                    place_icon(icon_host);
                    redraw_icon(icon_host);
                    apply_panel_state(EXPANDED.load(Ordering::SeqCst), webview.as_ref());
                }
                Command::Show => {
                    if !SHOWN.swap(true, Ordering::SeqCst) && CFG_ENABLED.load(Ordering::SeqCst) {
                        if EXPANDED.load(Ordering::SeqCst) {
                            unsafe {
                                ShowWindow(host, SW_SHOWNOACTIVATE);
                            }
                        } else if CFG_ICON_VISIBLE.load(Ordering::SeqCst) {
                            place_icon(icon_host);
                            redraw_icon(icon_host);
                            unsafe {
                                ShowWindow(icon_host, SW_SHOWNOACTIVATE);
                            }
                        }
                    }
                }
                Command::Hide => {
                    if SHOWN.swap(false, Ordering::SeqCst) {
                        unsafe {
                            ShowWindow(host, SW_HIDE);
                            ShowWindow(icon_host, SW_HIDE);
                        }
                    }
                }
                _ => {}
            }
        }

        let mut message = unsafe { std::mem::zeroed::<MSG>() };
        while unsafe { PeekMessageW(&mut message, std::ptr::null_mut(), 0, 0, PM_REMOVE) } != 0 {
            unsafe {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }

        thread::sleep(Duration::from_millis(2));
    }
}

#[cfg(not(windows))]
fn run(_receiver: Receiver<Command>) {}

// ------------------------------------------------------------------- webview

#[cfg(windows)]
fn build_webview(host: *mut core::ffi::c_void, commands: Sender<Command>) -> Option<wry::WebView> {
    use raw_window_handle::{RawWindowHandle, Win32WindowHandle, WindowHandle};
    use std::num::NonZeroIsize;

    let handle = Win32WindowHandle::new(NonZeroIsize::new(host as isize)?);
    let handle = unsafe { WindowHandle::borrow_raw(RawWindowHandle::Win32(handle)) };

    let scale = scale_for(host);
    let width = (PANEL_W as f32 * scale).round().max(1.0) as u32;
    let height = (PANEL_H as f32 * scale).round().max(1.0) as u32;

    wry::WebViewBuilder::new()
        .with_html(PANEL_HTML)
        .with_ipc_handler(move |request: wry::http::Request<String>| {
            let message = request.body().trim().to_string();
            let command = if message == "expand" {
                Some(Command::Expand)
            } else if message == "collapse" {
                Some(Command::Collapse)
            } else {
                message
                    .strip_prefix("export:")
                    .map(|id| Command::Export(id.to_string()))
            };
            if let Some(command) = command {
                let _ = commands.send(command);
            }
        })
        .with_bounds(wry_rect(width as i32, height as i32))
        .build_as_child(&handle)
        .ok()
}

// No non-Windows stub here: `run` is a no-op off Windows, so this function has
// no callers there. Keeping a stub would drag the Windows-only `wry` crate into
// the Linux/macOS build, which does not depend on it (see Cargo.toml).

/// Exports one id with whatever the settings page currently says, and records it
/// in the history so the run is visible once the window comes back.
fn run_export(id: &str) -> bool {
    let ids = crate::extract::extract_lcsc_ids(id);
    if ids.is_empty() {
        return false;
    }
    let Some(state) = STATE.get() else {
        return false;
    };
    let request = state.lock().ok().and_then(|state| {
        (!state.export_running).then(|| ExportRequest::from_state(&state, ids.clone()))
    });
    let Some(request) = request else {
        return false;
    };

    if let Ok(mut state) = state.lock() {
        let stamp = chrono::Local::now().format("%H:%M:%S").to_string();
        let label = crate::ui::locale::t("Quick export: ", "快速导出: ");
        state
            .history
            .insert(0, (stamp, format!("{label}{}", ids.join(", "))));
        if state.history.len() > 50 {
            state.history.pop();
        }
    }

    crate::exporter::spawn_export(Arc::clone(state), request);
    true
}

/// Hands a press on the mark to the window manager.
///
/// `WM_NCLBUTTONDOWN` with `HTCAPTION` makes DefWindowProc enter its own modal
/// move loop. That loop lives in the window manager and moves the window in
/// lockstep with the pointer, so no DOM event, IPC hop or WebView redraw is
/// involved. The call is synchronous: the modal loop has to start while the
/// button is still pressed, and it pumps the thread's messages itself, so the
/// panel loop stays responsive for the whole drag.
#[cfg(windows)]
/// Records the card's screen origin when a caption drag begins. The collapsed
/// host is larger than the card, so its rect has to be inset by the shadow pad.
#[cfg(windows)]
fn begin_drag(host: *mut core::ffi::c_void) {
    let mut rect = unsafe { std::mem::zeroed::<windows_sys::Win32::Foundation::RECT>() };
    unsafe {
        GetWindowRect(host, &mut rect);
    }
    let (left, top, _) = card_rect(host, &rect);
    DRAG_ORIGIN_X.store(left, Ordering::SeqCst);
    DRAG_ORIGIN_Y.store(top, Ordering::SeqCst);
}

/// Converts a host window rect into card coordinates (left, top, right).
#[cfg(windows)]
fn card_rect(
    host: *mut core::ffi::c_void,
    rect: &windows_sys::Win32::Foundation::RECT,
) -> (i32, i32, i32) {
    let is_icon = host as isize == ICON_HOST.load(Ordering::SeqCst);
    let pad = if is_icon {
        (PAD as f32 * scale_for(host)).round() as i32
    } else {
        0
    };
    (rect.left + pad, rect.top + pad, rect.right - pad)
}

/// Runs after DefWindowProc's modal move loop returns. A caption drag that left
/// the window where it was is a click, so the panel opens instead.
#[cfg(windows)]
fn finish_sys_drag(host: *mut core::ffi::c_void) {
    let mut rect = unsafe { std::mem::zeroed::<windows_sys::Win32::Foundation::RECT>() };
    unsafe {
        GetWindowRect(host, &mut rect);
    }
    let (left, top, right) = card_rect(host, &rect);
    PANEL_RIGHT.store(right, Ordering::SeqCst);
    PANEL_TOP.store(top, Ordering::SeqCst);

    let dx = (left - DRAG_ORIGIN_X.load(Ordering::SeqCst)).abs();
    let dy = (top - DRAG_ORIGIN_Y.load(Ordering::SeqCst)).abs();
    if dx + dy <= 4 {
        CLICK_PENDING.store(true, Ordering::SeqCst);
    }
}

/// Moves the collapsed layered window so the card painted inside it lines up
/// with the expanded input window: same right edge, same top edge.
#[cfg(windows)]
fn place_icon(host: *mut core::ffi::c_void) {
    let scale = scale_for(host);
    let size = (icon_window_css() as f32 * scale).round() as i32;
    let pad = (PAD as f32 * scale).round() as i32;
    let x = PANEL_RIGHT.load(Ordering::SeqCst) + pad - size;
    let y = PANEL_TOP.load(Ordering::SeqCst) - pad;
    unsafe {
        SetWindowPos(host, HWND_TOPMOST, x, y, size, size, SWP_NOACTIVATE);
    }
}

#[cfg(windows)]
fn redraw_icon(host: *mut core::ffi::c_void) {
    let scale = scale_for(host);
    let size = (icon_window_css() as f32 * scale).round() as i32;
    let feedback = match FEEDBACK.load(Ordering::SeqCst) {
        1 => Some(true),
        -1 => Some(false),
        _ => None,
    };
    let opacity = (CFG_OPACITY.load(Ordering::SeqCst) as f32 / 100.0).clamp(0.4, 1.0);
    crate::ui::quick_icon::apply(
        host,
        size,
        scale,
        CFG_CARD_CSS.load(Ordering::SeqCst) as f32,
        opacity,
        feedback,
    );
}

#[cfg(windows)]
fn wry_rect(width: i32, height: i32) -> wry::Rect {
    wry::Rect {
        position: wry::dpi::Position::Physical(wry::dpi::PhysicalPosition::new(0, 0)),
        size: wry::dpi::Size::Physical(wry::dpi::PhysicalSize::new(
            width.max(1) as u32,
            height.max(1) as u32,
        )),
    }
}

// --------------------------------------------------------------------- tray

#[cfg(windows)]
fn add_tray_icon(host: *mut core::ffi::c_void) {
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Shell::{
        NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NOTIFYICONDATAW, Shell_NotifyIconW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{IDI_APPLICATION, LoadIconW};

    let instance = unsafe { GetModuleHandleW(std::ptr::null()) };
    let mut icon = unsafe { LoadIconW(instance, 1usize as *const u16) };
    if icon.is_null() {
        icon = unsafe { LoadIconW(std::ptr::null_mut(), IDI_APPLICATION) };
    }

    let mut data = unsafe { std::mem::zeroed::<NOTIFYICONDATAW>() };
    data.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    data.hWnd = host;
    data.uID = TRAY_ID;
    data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    data.uCallbackMessage = WM_TRAY;
    data.hIcon = icon;
    for (slot, value) in data.szTip.iter_mut().zip(utf16("LcscSeekTools").iter()) {
        *slot = *value;
    }
    unsafe {
        Shell_NotifyIconW(NIM_ADD, &data);
    }
}

#[cfg(not(windows))]
fn add_tray_icon(_host: *mut core::ffi::c_void) {}

#[cfg(windows)]
fn remove_tray_icon(host: *mut core::ffi::c_void) {
    use windows_sys::Win32::UI::Shell::{NIM_DELETE, NOTIFYICONDATAW, Shell_NotifyIconW};

    let mut data = unsafe { std::mem::zeroed::<NOTIFYICONDATAW>() };
    data.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    data.hWnd = host;
    data.uID = TRAY_ID;
    unsafe {
        Shell_NotifyIconW(NIM_DELETE, &data);
    }
}

#[cfg(not(windows))]
fn remove_tray_icon(_host: *mut core::ffi::c_void) {}

#[cfg(windows)]
fn show_main_window() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SW_RESTORE, SW_SHOW, SetForegroundWindow, ShowWindow,
    };

    let main = MAIN.load(Ordering::SeqCst) as *mut core::ffi::c_void;
    if main.is_null() {
        return;
    }
    unsafe {
        ShowWindow(main, SW_RESTORE);
        ShowWindow(main, SW_SHOW);
        SetForegroundWindow(main);
    }
}

#[cfg(not(windows))]
fn show_main_window() {}

#[cfg(windows)]
fn show_tray_menu(host: *mut core::ffi::c_void) {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreatePopupMenu, DestroyMenu, GetCursorPos, MF_SEPARATOR, MF_STRING,
        PostMessageW, SetForegroundWindow, TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RIGHTBUTTON,
        TrackPopupMenu, WM_NULL,
    };

    let show = utf16(crate::ui::locale::t("Show LcscSeekTools", "显示主窗口"));
    let quit = utf16(crate::ui::locale::t("Quit", "退出"));

    unsafe {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return;
        }
        AppendMenuW(menu, MF_STRING, MENU_SHOW, show.as_ptr());
        AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
        AppendMenuW(menu, MF_STRING, MENU_QUIT, quit.as_ptr());

        let mut point = POINT { x: 0, y: 0 };
        GetCursorPos(&mut point);

        // The menu dismisses itself as soon as another window takes focus, so
        // the host has to be foreground while it is up.
        SetForegroundWindow(host);
        TrackPopupMenu(
            menu,
            TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RIGHTBUTTON,
            point.x,
            point.y,
            0,
            host,
            std::ptr::null(),
        );
        PostMessageW(host, WM_NULL, 0, 0);
        DestroyMenu(menu);
    }
}

#[cfg(not(windows))]
fn show_tray_menu(_host: *mut core::ffi::c_void) {}

// ------------------------------------------------------------------ helpers

/// Rounds the expanded input window's corners.
///
/// Only the ordinary WebView host needs this — the collapsed widget already has
/// rounded corners painted into its bitmap. Win11 draws a wide soft shadow
/// around a top-level popup and none of the usual switches remove it, which is
/// exactly why the collapsed widget no longer uses an opaque popup at all.
#[cfg(windows)]
fn round_corners(host: *mut core::ffi::c_void) {
    use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;

    const CORNER_PREFERENCE: u32 = 33;
    const ROUND: u32 = 2;
    const NCRENDERING_POLICY: u32 = 2;
    const NCRP_DISABLED: u32 = 1;

    let round = ROUND;
    let disabled = NCRP_DISABLED;
    unsafe {
        DwmSetWindowAttribute(
            host,
            NCRENDERING_POLICY,
            std::ptr::addr_of!(disabled).cast(),
            std::mem::size_of::<u32>() as u32,
        );
        DwmSetWindowAttribute(
            host,
            CORNER_PREFERENCE,
            std::ptr::addr_of!(round).cast(),
            std::mem::size_of::<u32>() as u32,
        );
    }
}

#[cfg(not(windows))]
fn round_corners(_host: *mut core::ffi::c_void) {}

/// Device pixels per CSS pixel, read from the DC. The `HiDpi` module would say
/// this directly, but it is not one of the windows-sys features this crate
/// enables, and the GDI route needs nothing new.
#[cfg(windows)]
fn scale_for(host: *mut core::ffi::c_void) -> f32 {
    use windows_sys::Win32::Graphics::Gdi::{GetDC, GetDeviceCaps, LOGPIXELSX, ReleaseDC};

    unsafe {
        let dc = GetDC(host);
        if dc.is_null() {
            return 1.0;
        }
        let dpi = GetDeviceCaps(dc, LOGPIXELSX as i32);
        ReleaseDC(host, dc);
        if dpi <= 0 { 1.0 } else { dpi as f32 / 96.0 }
    }
}

#[cfg(windows)]
fn system_scale() -> f32 {
    scale_for(std::ptr::null_mut())
}

#[cfg(windows)]
fn work_area() -> (i32, i32, i32, i32) {
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::UI::WindowsAndMessaging::{SPI_GETWORKAREA, SystemParametersInfoW};

    let mut rect = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    let ok = unsafe {
        SystemParametersInfoW(SPI_GETWORKAREA, 0, std::ptr::addr_of_mut!(rect).cast(), 0)
    };
    if ok == 0 {
        (0, 0, 1280, 800)
    } else {
        (rect.left, rect.top, rect.right, rect.bottom)
    }
}

/// Top-left of the panel for `width`: the stored position once the user has
/// dragged it, the bottom-right corner of the work area until then.
#[cfg(windows)]
fn panel_origin(metrics: Metrics, width: i32) -> (i32, i32) {
    let right = PANEL_RIGHT.load(Ordering::SeqCst);
    let top = PANEL_TOP.load(Ordering::SeqCst);
    if right == 0 {
        let (_, _, area_right, area_bottom) = work_area();
        let (_, panel_h) = metrics.panel();
        (
            area_right - width - metrics.margin(),
            area_bottom - panel_h - metrics.margin(),
        )
    } else {
        (right - width, top)
    }
}

#[cfg(windows)]
unsafe extern "system" fn window_proc(
    hwnd: *mut core::ffi::c_void,
    message: u32,
    wparam: usize,
    lparam: isize,
) -> isize {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetCursorPos, SendMessageW, WM_ERASEBKGND, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_RBUTTONUP,
    };

    let is_icon = hwnd as isize == ICON_HOST.load(Ordering::SeqCst);

    // The layered icon host gets its pixels from UpdateLayeredWindow; letting
    // DefWindowProc erase a background would overwrite that surface.
    if is_icon && message == WM_ERASEBKGND {
        return 1;
    }

    // A press on the collapsed card hands the pointer to the window manager's
    // modal move loop. It is the same 1:1 system drag as before, just started
    // from the layered window's own WndProc instead of a WebView IPC message.
    if is_icon && message == WM_LBUTTONDOWN {
        begin_drag(hwnd);
        let mut point = POINT { x: 0, y: 0 };
        unsafe {
            GetCursorPos(&mut point);
        }
        let packed = ((point.y as u16 as isize) << 16) | (point.x as u16 as isize);
        return unsafe { SendMessageW(hwnd, WM_NCLBUTTONDOWN, HTCAPTION, packed) } as isize;
    }

    if message == WM_TRAY {
        let event = (lparam as u32) & 0xFFFF;
        if event == WM_LBUTTONUP {
            if CFG_ICON_VISIBLE.load(Ordering::SeqCst) {
                show_main_window();
            } else {
                // With the desktop icon hidden the tray is the only entry to
                // the quick input, so open it directly.
                send(Command::Expand);
            }
        } else if event == WM_RBUTTONUP {
            show_tray_menu(hwnd);
        }
        return 0;
    }

    if message == WM_COMMAND {
        match wparam & 0xFFFF {
            MENU_SHOW => {
                show_main_window();
                return 0;
            }
            MENU_QUIT => {
                QUIT.store(true, Ordering::SeqCst);
                remove_tray_icon(hwnd);
                let main = MAIN.load(Ordering::SeqCst) as *mut core::ffi::c_void;
                if !main.is_null() {
                    unsafe {
                        windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW(
                            main, WM_CLOSE, 0, 0,
                        );
                    }
                }
                return 0;
            }
            _ => {}
        }
    }

    if message == WM_NCLBUTTONDOWN && wparam == HTCAPTION {
        // DefWindowProc blocks inside the window manager's move loop until the
        // button is released; the panel thread's own loop keeps being pumped by
        // that modal loop, so nothing stalls.
        let result = unsafe {
            windows_sys::Win32::UI::WindowsAndMessaging::DefWindowProcW(
                hwnd, message, wparam, lparam,
            )
        };
        finish_sys_drag(hwnd);
        return result;
    }

    unsafe {
        windows_sys::Win32::UI::WindowsAndMessaging::DefWindowProcW(hwnd, message, wparam, lparam)
    }
}

fn utf16(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(windows)]
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetWindowRect, HWND_TOPMOST, SWP_NOACTIVATE, SetWindowPos,
};

const PANEL_HTML: &str = r##"<!doctype html>
<html><head><meta charset="utf-8">
<style>
  /* The bar fills the expanded window: window width alone decides how much is
     visible. The collapsed widget is a different, self-painted window. */
  html,body{margin:0;height:100%;overflow:hidden;background:transparent;
    font-family:"Segoe UI","Microsoft YaHei",sans-serif;}
  .bar{display:flex;align-items:center;gap:6px;
    width:calc(100% - 6px);height:calc(100% - 6px);margin:3px;
    box-sizing:border-box;padding:0;overflow:hidden;background:#fff;
    border:1px solid #E5E5E5;border-radius:12px;}
  body:not(.expanded) .bar{justify-content:center;}
  /* Collapsed, the input and button are removed from the layout entirely.
     Left in, the input is squeezed to the window's right edge and its focused
     1px border shows as a blue sliver beside the mark. */
  body:not(.expanded) input, body:not(.expanded) button{display:none;}
  .logo{position:relative;flex:none;width:40px;height:40px;display:grid;
    place-items:center;border-radius:10px;cursor:pointer;user-select:none;}
  .logo:hover svg{opacity:.72;}
  .logo svg{width:26px;height:26px;pointer-events:none;}
  body:not(.expanded) .logo svg{width:28px;height:28px;}
  .dot{position:absolute;top:2px;right:2px;width:7px;height:7px;border-radius:50%;
    background:#52C41A;opacity:0;transition:opacity .15s;}
  input{flex:1;min-width:0;height:32px;box-sizing:border-box;border:1px solid #D9D9D9;
    border-radius:6px;padding:0 8px;font-size:13px;color:#1F1F1F;outline:none;
    background:#fff;}
  input:focus{border-color:#1677FF;box-shadow:0 0 0 2px rgba(22,119,255,.2);}
  button{flex:none;width:32px;height:32px;border:0;border-radius:6px;background:#1677FF;
    cursor:pointer;display:grid;place-items:center;}
  button:hover{background:#4096FF;}
  button svg{width:16px;height:16px;}
</style></head>
<body>
<div class="bar">
  <div class="logo" id="logo" title="收起">
    <svg viewBox="0 0 1024 1024" fill="none">
      <circle cx="512" cy="512" r="450" stroke="#163b52" stroke-width="100"/>
      <path d="M512 217v589M512 806 252 546M512 806l260-260" stroke="#f26b38"
            stroke-width="100" stroke-linecap="round" stroke-linejoin="round"/>
    </svg>
    <span class="dot" id="dot"></span>
  </div>
  <input id="part" placeholder="输入编号，如 C2040" autocomplete="off" spellcheck="false">
  <button id="go" title="下载">
    <svg viewBox="0 0 24 24" fill="none" stroke="#fff" stroke-width="2"
         stroke-linecap="round" stroke-linejoin="round">
      <path d="M12 3v11M8 10l4 4 4-4M4 17v2.5A1.5 1.5 0 0 0 5.5 21h13a1.5 1.5 0 0 0 1.5-1.5V17"/>
    </svg>
  </button>
</div>
<script>
  const post = (m) => { if (window.ipc) window.ipc.postMessage(m); };
  const part = document.getElementById('part');
  const logo = document.getElementById('logo');
  const dot = document.getElementById('dot');

  // Dragging belongs to the separate collapsed window. In the expanded bar the
  // mark is simply the button that folds it back.
  logo.onclick = () => post('collapse');
  window.lcscseektoolsExpanded = (on) => {
    document.body.classList.toggle('expanded', on);
    if (on) setTimeout(() => part.focus(), 120);
  };

  const submit = () => {
    const value = part.value.trim();
    if (!value) return;
    post('export:' + value);
    part.value = '';
  };
  document.getElementById('go').onclick = submit;
  part.addEventListener('keydown', (e) => {
    if (e.key === 'Enter') submit();
    if (e.key === 'Escape') post('collapse');
  });

  window.lcscseektoolsResult = (ok) => {
    dot.style.background = ok ? '#52C41A' : '#FF4D4F';
    dot.style.opacity = '1';
    clearTimeout(window.__lcscseektoolsDot);
    window.__lcscseektoolsDot = setTimeout(() => { dot.style.opacity = '0'; }, 2200);
  };
</script>
</body></html>"##;
