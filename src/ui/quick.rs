//! The desktop quick panel: a small always-on-top window that appears once the
//! main window is closed, so one part number can be exported without bringing
//! the app back up.
//!
//! It follows the same recipe Snow Shot's floating palette uses: a native window
//! created with `WS_POPUP | WS_EX_TOOLWINDOW | WS_EX_TOPMOST` from the very
//! first call, rather than a framework window whose style is rewritten
//! afterwards. The content is a small HTML page in a WebView, which is how the
//! preview tab already works, so the panel is styled like the rest of the app.
//!
//! The same thread owns the notification-area icon: left click brings the main
//! window back, right click offers 显示主窗口 / 退出.

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicIsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::Duration;

use crate::exporter::ExportRequest;
use crate::monitor::MonitorState;

pub const PANEL_W: i32 = 48;
pub const PANEL_H: i32 = 48;
pub const EXPANDED_W: i32 = 320;
const MARGIN: i32 = 24;

const CLASS_NAME: &str = "SeExQuickPanel";
const WINDOW_TITLE: &str = "SeEx Quick";

const WM_TRAY: u32 = 0x8000 + 1; // WM_APP + 1
const TRAY_ID: u32 = 1;
const MENU_SHOW: usize = 1001;
const MENU_QUIT: usize = 1002;
const WM_COMMAND: u32 = 0x0111;
const WM_CLOSE: u32 = 0x0010;

enum Command {
    Show,
    Hide,
    /// Widen or narrow the panel. The WebView is a child window of its own and
    /// does not follow the host's size, so it has to be told separately.
    Expand,
    Collapse,
    /// Export this part number with the current settings.
    Export(String),
}

static CHANNEL: OnceLock<Sender<Command>> = OnceLock::new();
static STATE: OnceLock<Arc<Mutex<MonitorState>>> = OnceLock::new();
/// The main window, so the tray can bring it back and ask it to quit.
static MAIN: AtomicIsize = AtomicIsize::new(0);
/// Set when the tray's 退出 is chosen; the close handler reads it to let the
/// window actually go.
static QUIT: AtomicBool = AtomicBool::new(false);
/// Where the panel sits. Zero means "not placed yet", which puts it at the
/// bottom-right of the work area.
static PANEL_RIGHT: AtomicI32 = AtomicI32::new(0);
static PANEL_TOP: AtomicI32 = AtomicI32::new(0);
static DRAG_ORIGIN_X: AtomicI32 = AtomicI32::new(0);
static DRAG_ORIGIN_Y: AtomicI32 = AtomicI32::new(0);
/// The DPI scale captured when a drag begins, so the move handler never has to
/// ask GDI again — that call was the bulk of the drag stutter.
static DRAG_SCALE: AtomicI32 = AtomicI32::new(1000);
/// The panel's size in device pixels, captured with the drag origin.
static DRAG_WIDTH: AtomicI32 = AtomicI32::new(0);
static DRAG_HEIGHT: AtomicI32 = AtomicI32::new(0);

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
        CreateWindowExW, DefWindowProcW, DispatchMessageW, MSG, PM_REMOVE, PeekMessageW,
        RegisterClassW, SW_HIDE, SW_SHOWNOACTIVATE, ShowWindow, TranslateMessage, WNDCLASSW,
        WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
    };

    unsafe {
        let _ = CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
    }

    let class_name = utf16(CLASS_NAME);
    let title = utf16(WINDOW_TITLE);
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
    let (x, y) = panel_origin(metrics, panel_w);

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

    let (ipc_tx, ipc_rx) = channel::<Command>();
    let webview = build_webview(host, ipc_tx);
    round_corners(host);
    add_tray_icon(host);

    let mut shown = false;
    loop {
        while let Ok(command) = ipc_rx.try_recv() {
            match command {
                Command::Expand => {
                    let metrics = Metrics {
                        scale: scale_for(host),
                    };
                    let (_, panel_h) = metrics.panel();
                    let width = metrics.expanded();
                    let (x, y) = panel_origin(metrics, width);
                    unsafe {
                        SetWindowPos(host, HWND_TOPMOST, x, y, width, panel_h, SWP_NOACTIVATE);
                    }
                    if let Some(webview) = webview.as_ref() {
                        let _ = webview.set_bounds(wry_rect(width, panel_h));
                    }
                }
                Command::Collapse => {
                    let metrics = Metrics {
                        scale: scale_for(host),
                    };
                    let (panel_w, panel_h) = metrics.panel();
                    let (x, y) = panel_origin(metrics, panel_w);
                    unsafe {
                        SetWindowPos(host, HWND_TOPMOST, x, y, panel_w, panel_h, SWP_NOACTIVATE);
                    }
                    if let Some(webview) = webview.as_ref() {
                        let _ = webview.set_bounds(wry_rect(panel_w, panel_h));
                    }
                }
                Command::Export(id) => {
                    let ok = run_export(&id);
                    if let Some(webview) = webview.as_ref() {
                        let _ = webview.evaluate_script(&format!(
                            "window.seexResult && window.seexResult({})",
                            if ok { "true" } else { "false" }
                        ));
                    }
                }

                _ => {}
            }
        }

        while let Ok(command) = receiver.try_recv() {
            match command {
                Command::Show => {
                    if !shown {
                        shown = true;
                        let metrics = Metrics {
                            scale: scale_for(host),
                        };
                        let (panel_w, panel_h) = metrics.panel();
                        let (x, y) = panel_origin(metrics, panel_w);
                        unsafe {
                            SetWindowPos(
                                host,
                                HWND_TOPMOST,
                                x,
                                y,
                                panel_w,
                                panel_h,
                                SWP_NOACTIVATE,
                            );
                            ShowWindow(host, SW_SHOWNOACTIVATE);
                        }
                    }
                }
                Command::Hide => {
                    if shown {
                        shown = false;
                        unsafe {
                            ShowWindow(host, SW_HIDE);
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
            // Drag moves are applied here rather than through the channel: the
            // round trip cost a frame, which is what made dragging feel laggy.
            if message == "dragstart" {
                begin_drag(host);
                return;
            }
            if let Some(rest) = message.strip_prefix("drag:") {
                let mut parts = rest.split(',');
                let dx = parts.next().and_then(|value| value.parse::<i32>().ok());
                let dy = parts.next().and_then(|value| value.parse::<i32>().ok());
                if let (Some(dx), Some(dy)) = (dx, dy) {
                    apply_drag(host, dx, dy);
                }
                return;
            }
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

#[cfg(not(windows))]
fn build_webview(
    _host: *mut core::ffi::c_void,
    _commands: Sender<Command>,
) -> Option<wry::WebView> {
    None
}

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
    let request = state
        .lock()
        .ok()
        .map(|state| ExportRequest::from_state(&state, ids.clone()));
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

/// Records where the window and the pointer were when a drag began.
#[cfg(windows)]
fn begin_drag(host: *mut core::ffi::c_void) {
    let mut rect = unsafe { std::mem::zeroed::<windows_sys::Win32::Foundation::RECT>() };
    unsafe {
        GetWindowRect(host, &mut rect);
    }
    DRAG_ORIGIN_X.store(rect.left, Ordering::SeqCst);
    DRAG_ORIGIN_Y.store(rect.top, Ordering::SeqCst);
    DRAG_WIDTH.store(rect.right - rect.left, Ordering::SeqCst);
    DRAG_HEIGHT.store(rect.bottom - rect.top, Ordering::SeqCst);
    DRAG_SCALE.store((scale_for(host) * 1000.0) as i32, Ordering::SeqCst);
}

#[cfg(not(windows))]
fn begin_drag(_host: *mut core::ffi::c_void) {}

/// Moves the window by the pointer delta, in CSS pixels.
#[cfg(windows)]
fn apply_drag(host: *mut core::ffi::c_void, dx: i32, dy: i32) {
    let scale = DRAG_SCALE.load(Ordering::SeqCst) as f32 / 1000.0;
    let width = DRAG_WIDTH.load(Ordering::SeqCst);
    let height = DRAG_HEIGHT.load(Ordering::SeqCst);
    let x = DRAG_ORIGIN_X.load(Ordering::SeqCst) + (dx as f32 * scale).round() as i32;
    let y = DRAG_ORIGIN_Y.load(Ordering::SeqCst) + (dy as f32 * scale).round() as i32;
    unsafe {
        SetWindowPos(
            host,
            std::ptr::null_mut(),
            x,
            y,
            width,
            height,
            SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOSIZE,
        );
        PANEL_RIGHT.store(x + width, Ordering::SeqCst);
        PANEL_TOP.store(y, Ordering::SeqCst);
    }
}

#[cfg(not(windows))]
fn apply_drag(_host: *mut core::ffi::c_void, _dx: i32, _dy: i32) {}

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
    for (slot, value) in data.szTip.iter_mut().zip(utf16("SeEx").iter()) {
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

    let show = utf16(crate::ui::locale::t("Show SeEx", "显示主窗口"));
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

/// Rounds the panel's corners and turns off the system drop shadow.
///
/// The shadow DWM draws for a top-level window is sized for a normal window and
/// reads far too heavy around a 48px card, so the panel relies on its own 1px
/// border instead.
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
    use windows_sys::Win32::UI::WindowsAndMessaging::{WM_LBUTTONUP, WM_RBUTTONUP};

    if message == WM_TRAY {
        let event = (lparam as u32) & 0xFFFF;
        if event == WM_LBUTTONUP {
            show_main_window();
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

    unsafe {
        windows_sys::Win32::UI::WindowsAndMessaging::DefWindowProcW(hwnd, message, wparam, lparam)
    }
}

fn utf16(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(windows)]
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetWindowRect, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SetWindowPos,
};

const PANEL_HTML: &str = r##"<!doctype html>
<html><head><meta charset="utf-8">
<style>
  /* One layout, no show/hide toggling: the bar always fills the window, so the
     window width alone decides how much of it is visible. Collapsed it is 48px
     and shows just the mark; expanded it is 320px and the input and button fit. */
  html,body{margin:0;height:100%;overflow:hidden;background:transparent;
    font-family:"Segoe UI","Microsoft YaHei",sans-serif;}
  .bar{display:flex;align-items:center;gap:6px;width:100%;height:100%;
    box-sizing:border-box;padding:4px;overflow:hidden;background:#fff;
    border:1px solid #EDEDED;border-radius:12px;}
  /* Collapsed, the input and button are removed from the layout entirely.
     Left in, the input is squeezed to the window's right edge and its focused
     1px border shows as a blue sliver beside the mark. */
  body:not(.expanded) input, body:not(.expanded) button{display:none;}
  .logo{position:relative;flex:none;width:36px;height:36px;display:grid;
    place-items:center;border-radius:8px;cursor:pointer;user-select:none;}
  .logo:hover{background:#F5F5F5;}
  .logo svg{width:20px;height:20px;pointer-events:none;}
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
  <div class="logo" id="logo" title="SeEx（拖动可移动）">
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

  let expanded = false;
  let dragging = false;
  let startX = 0, startY = 0, moved = false;

  // Pointer capture keeps the moves coming once the cursor leaves this 48px
  // window; plain mousemove listeners stop firing at the window edge.
  logo.addEventListener('pointerdown', (e) => {
    dragging = true;
    moved = false;
    startX = e.screenX;
    startY = e.screenY;
    logo.setPointerCapture(e.pointerId);
    post('dragstart');
    e.preventDefault();
  });
  let lastDx = 0, lastDy = 0;
  logo.addEventListener('pointermove', (e) => {
    if (!dragging) return;
    const dx = e.screenX - startX;
    const dy = e.screenY - startY;
    if (Math.abs(dx) + Math.abs(dy) > 3) moved = true;
    // Every post crosses the WebView IPC boundary and wakes the host loop, so
    // sub-pixel jitter is dropped and only real movement is forwarded.
    if (!moved) return;
    if (Math.abs(dx - lastDx) < 2 && Math.abs(dy - lastDy) < 2) return;
    lastDx = dx; lastDy = dy;
    post('drag:' + dx + ',' + dy);
  });
  logo.addEventListener('pointerup', (e) => {
    if (!dragging) return;
    dragging = false;
    logo.releasePointerCapture(e.pointerId);
    if (moved) return;
    expanded = !expanded;
    document.body.classList.toggle('expanded', expanded);
    post(expanded ? 'expand' : 'collapse');
    if (expanded) setTimeout(() => part.focus(), 120);
  });

  const submit = () => {
    const value = part.value.trim();
    if (!value) return;
    post('export:' + value);
    part.value = '';
  };
  document.getElementById('go').onclick = submit;
  part.addEventListener('keydown', (e) => {
    if (e.key === 'Enter') submit();
    if (e.key === 'Escape') {
      expanded = false;
      document.body.classList.remove('expanded');
      post('collapse');
    }
  });

  window.seexResult = (ok) => {
    dot.style.background = ok ? '#52C41A' : '#FF4D4F';
    dot.style.opacity = '1';
    clearTimeout(window.__seexDot);
    window.__seexDot = setTimeout(() => { dot.style.opacity = '0'; }, 2200);
  };
</script>
</body></html>"##;
