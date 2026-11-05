//! The desktop quick panel: a small always-on-top window that appears once the
//! main window is minimised, so one part number can be exported without
//! restoring the app.
//!
//! It follows the same recipe Snow Shot's floating palette uses: a native
//! window created with `WS_POPUP | WS_EX_TOOLWINDOW | WS_EX_TOPMOST` from the
//! very first call, rather than a framework window whose style is rewritten
//! afterwards. The content is a small HTML page in a WebView, which is how the
//! preview tab already works, so the panel is styled like the rest of the app.

use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use crate::exporter::ExportRequest;
use crate::monitor::MonitorState;

pub const PANEL_W: i32 = 48;
pub const PANEL_H: i32 = 48;
pub const EXPANDED_W: i32 = 320;
const MARGIN: i32 = 24;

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

const CLASS_NAME: &str = "SeExQuickPanel";
const WINDOW_TITLE: &str = "SeEx Quick";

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
static HWND: AtomicIsize = AtomicIsize::new(0);

/// Remembers the state the panel exports with. Call once, before showing it.
pub fn init(state: Arc<Mutex<MonitorState>>) {
    let _ = STATE.set(state);
}

pub fn show() {
    send(Command::Show);
}

pub fn hide() {
    send(Command::Hide);
}

fn send(command: Command) {
    let sender = CHANNEL.get_or_init(|| {
        let (tx, rx) = channel();
        thread::spawn(move || run(rx));
        tx
    });
    let _ = sender.send(command);
}

#[cfg(windows)]
fn run(receiver: Receiver<Command>) {
    use windows_sys::Win32::Foundation::HWND;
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
    class.style = 0;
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
    let (x, y) = anchor(metrics, panel_w);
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
    HWND.store(host as isize, Ordering::SeqCst);

    let (ipc_tx, ipc_rx) = channel::<Command>();
    let webview = build_webview(host, ipc_tx);
    round_corners(host);

    let mut shown = false;
    let mut last_tick = Instant::now();
    loop {
        while let Ok(command) = ipc_rx.try_recv() {
            match command {
                Command::Expand => {
                    let metrics = Metrics {
                        scale: scale_for(host),
                    };
                    let (_, panel_h) = metrics.panel();
                    let width = metrics.expanded();
                    let (x, y) = anchor(metrics, width);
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
                    let (x, y) = anchor(metrics, panel_w);
                    unsafe {
                        SetWindowPos(host, HWND_TOPMOST, x, y, panel_w, panel_h, SWP_NOACTIVATE);
                    }
                    if let Some(webview) = webview.as_ref() {
                        let _ = webview.set_bounds(wry_rect(panel_w, panel_h));
                    }
                }
                Command::Export(id) => run_export(&id),
                _ => {}
            }
        }

        while let Ok(command) = receiver.try_recv() {
            match command {
                Command::Show => {
                    if !shown {
                        shown = true;
                        let (x, y) = anchor(metrics, panel_w);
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

        if last_tick.elapsed() >= Duration::from_millis(16) {
            last_tick = Instant::now();
            thread::sleep(Duration::from_millis(8));
        }
    }
}

#[cfg(not(windows))]
fn run(_receiver: Receiver<Command>) {}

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
            let message = request.body().trim();
            let command = match message {
                "expand" => Some(Command::Expand),
                "collapse" => Some(Command::Collapse),
                other => other
                    .strip_prefix("export:")
                    .map(|id| Command::Export(id.to_string())),
            };
            if let Some(command) = command {
                let _ = commands.send(command);
            }
        })
        .with_bounds(wry::Rect {
            position: wry::dpi::Position::Physical(wry::dpi::PhysicalPosition::new(0, 0)),
            size: wry::dpi::Size::Physical(wry::dpi::PhysicalSize::new(width, height)),
        })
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

/// Exports one id with whatever the settings page currently says.
fn run_export(id: &str) {
    let ids = crate::extract::extract_lcsc_ids(id);
    if ids.is_empty() {
        return;
    }
    let Some(state) = STATE.get() else {
        return;
    };
    let request = state
        .lock()
        .ok()
        .map(|state| ExportRequest::from_state(&state, ids));
    if let Some(request) = request {
        crate::exporter::spawn_export(Arc::clone(state), request);
    }
}

/// The bounds the WebView controller should take. Physical pixels, because that
/// is what the controller is sized in.
fn wry_rect(width: i32, height: i32) -> wry::Rect {
    wry::Rect {
        position: wry::dpi::Position::Physical(wry::dpi::PhysicalPosition::new(0, 0)),
        size: wry::dpi::Size::Physical(wry::dpi::PhysicalSize::new(
            width.max(1) as u32,
            height.max(1) as u32,
        )),
    }
}

#[cfg(windows)]
fn round_corners(host: *mut core::ffi::c_void) {
    use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;

    const CORNER_PREFERENCE: u32 = 33;
    const ROUND: u32 = 2;
    let round = ROUND;
    unsafe {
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

/// Bottom-right of the work area, clear of the taskbar. The width is taken into
/// account so the panel keeps its right edge when it widens.
#[cfg(windows)]
fn anchor(metrics: Metrics, width: i32) -> (i32, i32) {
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
        return (1200, 800);
    }
    let (_, panel_h) = metrics.panel();
    (
        rect.right - width - metrics.margin(),
        rect.bottom - panel_h - metrics.margin(),
    )
}

#[cfg(not(windows))]
fn anchor(_metrics: Metrics, _width: i32) -> (i32, i32) {
    (1200, 800)
}

#[cfg(windows)]
unsafe extern "system" fn window_proc(
    hwnd: *mut core::ffi::c_void,
    message: u32,
    wparam: usize,
    lparam: isize,
) -> isize {
    unsafe {
        windows_sys::Win32::UI::WindowsAndMessaging::DefWindowProcW(hwnd, message, wparam, lparam)
    }
}

fn utf16(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(windows)]
use windows_sys::Win32::UI::WindowsAndMessaging::{HWND_TOPMOST, SWP_NOACTIVATE, SetWindowPos};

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
  .logo{flex:none;width:36px;height:36px;display:grid;place-items:center;
    border-radius:8px;cursor:pointer;}
  .logo:hover{background:#F5F5F5;}
  .logo svg{width:20px;height:20px;}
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
  <div class="logo" id="logo" title="SeEx">
    <svg viewBox="0 0 1024 1024" fill="none">
      <circle cx="512" cy="512" r="450" stroke="#163b52" stroke-width="100"/>
      <path d="M512 217v589M512 806 252 546M512 806l260-260" stroke="#f26b38"
            stroke-width="100" stroke-linecap="round" stroke-linejoin="round"/>
    </svg>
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
  let expanded = false;
  document.getElementById('logo').onclick = () => {
    expanded = !expanded;
    post(expanded ? 'expand' : 'collapse');
    if (expanded) setTimeout(() => part.focus(), 120);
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
    if (e.key === 'Escape') document.getElementById('logo').click();
  });
</script>
</body></html>"##;
