//! The Web tab's embedded copy of the LCEDA preview dialog.
//!
//! The dialog is not reimplemented here. A child WebView2 loads the LCSC
//! product page, opens its own "数据手册" modal and trims it down to the three
//! preview columns, so the SVG viewer and the WebGL 3D engine are exactly the
//! code the browser runs.
//!
//! WebView2 insists on being created together with a message loop. Running that
//! loop on GPUI's UI thread would re-enter GPUI while it is rendering, so the
//! WebView lives on a small dedicated thread with its own owned popup window;
//! that window follows the main window and is hidden whenever the Web tab is
//! not active.

#[cfg(windows)]
mod platform {
    use std::num::NonZeroIsize;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::{self, Receiver, Sender};
    use std::sync::{Mutex, OnceLock};
    use std::thread;
    use std::time::{Duration, Instant};

    use gpui_kit::{Bounds, Pixels, Window};
    use raw_window_handle::{
        HandleError, HasWindowHandle, RawWindowHandle, Win32WindowHandle, WindowHandle,
    };
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::{COLOR_WINDOW, ClientToScreen, HBRUSH, UpdateWindow};
    use windows_sys::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CS_HREDRAW, CS_VREDRAW, CreateWindowExW, DefWindowProcW, DispatchMessageW, GWL_EXSTYLE,
        GetClientRect, GetForegroundWindow, GetParent, GetWindowLongW, IsWindowVisible, MSG,
        PM_REMOVE, PeekMessageW, RegisterClassW, SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE,
        SWP_NOZORDER, SetWindowPos, ShowWindow, TranslateMessage, WNDCLASSW, WS_EX_TOOLWINDOW,
        WS_EX_TOPMOST, WS_POPUP,
    };
    use wry::dpi::{PhysicalPosition, PhysicalSize, Position, Size};

    const CLASS_NAME: &str = "LcscSeekToolsWebPreviewHost";

    /// Finds the public product page's own "数据手册" button, opens its dialog
    /// and keeps only the pin / pad / 3D columns visible. The whole viewport is
    /// covered by the dialog, so a click in the empty area can never reach the
    /// page and dismiss/reload it; once the columns are laid out the page tells
    /// the host it is ready, and only then is the hidden WebView shown.
    const PREVIEW_SCRIPT: &str = r##"
    (() => {
      if (window.__lcscseektoolsPreviewInstalled) return;
      window.__lcscseektoolsPreviewInstalled = true;
      let readyPosted = false;

      const notifyReady = () => {
        if (readyPosted) return;
        readyPosted = true;
        const post = () => {
          if (window.ipc && window.ipc.postMessage) {
            window.ipc.postMessage('lcscseektools-preview-ready');
          } else {
            setTimeout(post, 200);
          }
        };
        setTimeout(post, 350);
      };

      const styleDialog = (dialog) => {
        const row = Array.from(dialog.children).find(
          (node) => node.querySelector && node.querySelector('#containerId')
        );
        if (!row) return false;

        document.documentElement.style.overflow = 'hidden';
        document.body.style.overflow = 'hidden';
        document.body.style.background = '#ffffff';
        for (const child of Array.from(document.body.children)) {
          if (child !== dialog) child.style.display = 'none';
        }
        for (const child of Array.from(dialog.children)) {
          child.style.display = child === row ? 'flex' : 'none';
        }

        row.style.margin = '0';
        row.style.width = 'auto';
        row.style.alignItems = 'center';
        row.style.justifyContent = 'center';
        row.style.gap = '20px';
        for (const column of Array.from(row.children)) {
          column.style.flex = '0 0 auto';
        }

        // The product page labels its three columns 引脚 / 焊盘; LcscSeekTools calls them
        // 原理图符号 / PCB封装 so the wording matches the rest of the app. Only
        // the text node is replaced, so any icon beside the label survives.
        const RENAMES = { '引脚': '原理图符号', '焊盘': 'PCB封装' };
        for (const column of Array.from(row.children)) {
          for (const node of Array.from(column.querySelectorAll('*'))) {
            const label = (node.textContent || '').trim();
            const replacement = RENAMES[label];
            if (!replacement) continue;
            const walker = document.createTreeWalker(node, NodeFilter.SHOW_TEXT);
            let text;
            while ((text = walker.nextNode())) {
              if ((text.nodeValue || '').trim() === label) {
                text.nodeValue = replacement;
                break;
              }
            }
          }
        }

        dialog.style.position = 'fixed';
        dialog.style.inset = '0';
        dialog.style.width = '100vw';
        dialog.style.height = '100vh';
        dialog.style.maxWidth = 'none';
        dialog.style.maxHeight = 'none';
        dialog.style.margin = '0';
        dialog.style.padding = '0';
        dialog.style.border = '0';
        dialog.style.borderRadius = '0';
        dialog.style.boxShadow = 'none';
        dialog.style.background = '#ffffff';
        dialog.style.overflow = 'hidden';
        dialog.style.display = 'flex';
        dialog.style.alignItems = 'center';
        dialog.style.justifyContent = 'center';
        dialog.style.zIndex = '2147483647';
        dialog.style.transform = 'none';

        // `zoom` rather than `transform: scale()`: a transform forces the 3D
        // canvas to re-rasterise, which leaves it as a flat block of colour.
        // Zooming re-lays-out at the new size, so WebGL keeps drawing.
        const scale = Math.min(
          (window.innerWidth - 64) / 660,
          (window.innerHeight - 64) / 300,
          1.45
        );
        row.style.zoom = String(scale);

        if (dialog.dataset.lcscseektoolsShield !== '1') {
          dialog.dataset.lcscseektoolsShield = '1';
          const insideRow = (target) => {
            const currentRow = Array.from(dialog.children).find(
              (node) => node.querySelector && node.querySelector('#containerId')
            );
            return currentRow ? currentRow.contains(target) : false;
          };
          const swallow = (event) => {
            if (!insideRow(event.target)) event.stopPropagation();
          };
          dialog.addEventListener('pointerdown', swallow, true);
          dialog.addEventListener('mousedown', swallow, true);
          dialog.addEventListener('click', swallow, true);
          dialog.addEventListener('keydown', (event) => {
            if (event.key === 'Escape') event.stopPropagation();
          }, true);
        }

        notifyReady();
        return true;
      };

      const install = () => {
        const dialog = document.querySelector('[role="dialog"][data-state="open"]');
        if (!dialog) {
          const button =
            document.querySelector('#item-pdf') ||
            Array.from(document.querySelectorAll('button')).find(
              (node) => (node.textContent || '').trim() === '数据手册'
            );
          if (button) button.click();
          return;
        }
        styleDialog(dialog);
      };

      install();
      setInterval(install, 300);
    })();
    "##;

    #[derive(Clone, Debug)]
    struct PixelBounds {
        x: i32,
        y: i32,
        width: i32,
        height: i32,
    }

    enum Command {
        Show {
            id: String,
            bounds: PixelBounds,
            visible: bool,
        },
        /// Load the id again, keeping the window where it is.
        Reload(String),
        Hide,
    }

    static CHANNEL: OnceLock<Sender<Command>> = OnceLock::new();
    static LAST_ERROR: Mutex<Option<String>> = Mutex::new(None);
    /// Whether the page for the id on screen has laid its three panels out.
    ///
    /// The Preview tab draws its own "loading" line under the child window
    /// until this flips, so the user sees a reason for the empty area rather
    /// than a blank rectangle.
    static PAGE_READY: AtomicBool = AtomicBool::new(false);

    fn set_error(message: Option<String>) {
        if let Ok(mut slot) = LAST_ERROR.lock() {
            *slot = message;
        }
    }

    pub fn last_error() -> Option<String> {
        LAST_ERROR.lock().ok().and_then(|slot| slot.clone())
    }

    /// Whether the panels for the id on screen have finished loading.
    pub fn is_ready() -> bool {
        PAGE_READY.load(Ordering::SeqCst)
    }

    fn resolve_page_url(id: &str) -> Result<String, String> {
        crate::lceda::resolve_item_page_url_blocking(id)
            .map_err(|error| format!("could not resolve the LCSC product page: {error}"))
    }

    fn app_hwnd(window: &Window) -> Result<isize, String> {
        let handle =
            HasWindowHandle::window_handle(window).map_err(|error| format!("{error:?}"))?;
        match handle.as_raw() {
            RawWindowHandle::Win32(handle) => Ok(handle.hwnd.get()),
            _ => Err("the application window is not a Win32 window".to_string()),
        }
    }

    fn pixel_bounds(bounds: Bounds<Pixels>, scale: f32) -> PixelBounds {
        PixelBounds {
            x: (bounds.origin.x.as_f32() * scale).round() as i32,
            y: (bounds.origin.y.as_f32() * scale).round() as i32,
            width: (bounds.size.width.as_f32() * scale).round().max(1.0) as i32,
            height: (bounds.size.height.as_f32() * scale).round().max(1.0) as i32,
        }
    }

    fn client_origin(app: HWND) -> Option<(i32, i32)> {
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        let mut point = POINT { x: 0, y: 0 };
        let ok = unsafe { GetClientRect(app, &mut rect) };
        if ok == 0 {
            return None;
        }
        let ok = unsafe { ClientToScreen(app, &mut point) };
        if ok == 0 {
            return None;
        }
        Some((point.x, point.y))
    }

    fn physical_rect(width: i32, height: i32) -> wry::Rect {
        wry::Rect {
            position: Position::Physical(PhysicalPosition::new(0, 0)),
            size: Size::Physical(PhysicalSize::new(width.max(1) as u32, height.max(1) as u32)),
        }
    }

    /// Whether LcscSeekTools, or the browser window it owns, is the window in front.
    fn app_in_front(app: HWND) -> bool {
        let front = unsafe { GetForegroundWindow() };
        !front.is_null() && (front == app || unsafe { GetParent(front) } == app)
    }

    /// Whether the user pinned the window above everything else. A pinned app is
    /// treated as "in front" so the browser keeps sitting over its own surface.
    fn app_pinned(app: HWND) -> bool {
        let style = unsafe { GetWindowLongW(app, GWL_EXSTYLE) } as u32;
        style & WS_EX_TOPMOST != 0
    }

    /// Moves the browser window over the page area.
    ///
    /// `hWndInsertAfter = NULL` is `HWND_TOP`, so a bare `SetWindowPos` lifts the
    /// browser above every other application on each follow tick — that is what
    /// made LcscSeekTools look permanently pinned. The browser only has to sit above
    /// GPUI's own composited surface while LcscSeekTools is the active app, or while the
    /// user has pinned the window; once another window comes forward it must be
    /// free to fall behind.
    fn place_host(host: HWND, app: HWND, x: i32, y: i32, width: i32, height: i32) {
        let mut flags = SWP_NOACTIVATE;
        if !app_in_front(app) && !app_pinned(app) {
            flags |= SWP_NOZORDER;
        }
        unsafe {
            SetWindowPos(host, std::ptr::null_mut(), x, y, width, height, flags);
        }
    }

    struct RawWindow(isize);

    impl HasWindowHandle for RawWindow {
        fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
            let handle =
                Win32WindowHandle::new(NonZeroIsize::new(self.0).ok_or(HandleError::Unavailable)?);
            Ok(unsafe { WindowHandle::borrow_raw(RawWindowHandle::Win32(handle)) })
        }
    }

    unsafe extern "system" fn window_proc(
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
    }

    fn utf16(value: &str) -> Vec<u16> {
        value.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn create_host(app: HWND, bounds: &PixelBounds) -> Option<HWND> {
        let class_name = utf16(CLASS_NAME);
        let title = utf16("LcscSeekTools Web preview");
        let instance = unsafe { GetModuleHandleW(std::ptr::null()) };
        if instance.is_null() {
            return None;
        }

        let mut class = unsafe { std::mem::zeroed::<WNDCLASSW>() };
        class.style = CS_HREDRAW | CS_VREDRAW;
        class.lpfnWndProc = Some(window_proc);
        class.hInstance = instance;
        class.hbrBackground = (COLOR_WINDOW + 1) as HBRUSH;
        class.lpszClassName = class_name.as_ptr();
        unsafe {
            RegisterClassW(&class);
        }

        let (origin_x, origin_y) = client_origin(app)?;
        let host = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                class_name.as_ptr(),
                title.as_ptr(),
                WS_POPUP,
                origin_x + bounds.x,
                origin_y + bounds.y,
                bounds.width,
                bounds.height,
                app,
                std::ptr::null_mut(),
                instance,
                std::ptr::null_mut(),
            )
        };
        if host.is_null() {
            return None;
        }
        unsafe {
            UpdateWindow(host);
        }
        Some(host)
    }

    fn run(
        app: isize,
        initial_id: String,
        initial_bounds: PixelBounds,
        initial_visible: bool,
        receiver: Receiver<Command>,
    ) {
        let app = app as HWND;
        unsafe {
            let _ = CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
        }
        let Some(host) = create_host(app, &initial_bounds) else {
            set_error(Some(
                "could not create the embedded browser window".to_string(),
            ));
            return;
        };

        let mut current_id = initial_id.clone();
        let mut bounds = initial_bounds;
        let mut visible = initial_visible;
        let mut last_position = (0, 0);
        let mut last_follow = Instant::now();
        let mut page_ready = false;
        let mut host_visible = false;

        let initial_url = match resolve_page_url(&initial_id) {
            Ok(url) => {
                set_error(None);
                url
            }
            Err(error) => {
                set_error(Some(error));
                "about:blank".to_string()
            }
        };

        let webview = match wry::WebViewBuilder::new()
            .with_url(initial_url)
            .with_bounds(physical_rect(bounds.width, bounds.height))
            .with_initialization_script(PREVIEW_SCRIPT)
            .with_ipc_handler(move |request: wry::http::Request<String>| {
                if request.body().trim() == "lcscseektools-preview-ready" {
                    PAGE_READY.store(true, Ordering::SeqCst);
                }
            })
            .with_devtools(cfg!(debug_assertions))
            .build_as_child(&RawWindow(host as isize))
        {
            Ok(webview) => {
                set_error(None);
                Some(webview)
            }
            Err(error) => {
                set_error(Some(error.to_string()));
                None
            }
        };

        let mut message = unsafe { std::mem::zeroed::<MSG>() };
        loop {
            let mut handled = false;
            while let Ok(command) = receiver.try_recv() {
                handled = true;
                match command {
                    Command::Show {
                        id,
                        bounds: next,
                        visible: next_visible,
                    } => {
                        bounds = next;
                        visible = next_visible;
                        if let Some(webview) = webview.as_ref() {
                            if current_id != id {
                                current_id = id;
                                page_ready = false;
                                PAGE_READY.store(false, Ordering::SeqCst);
                                host_visible = false;
                                unsafe {
                                    ShowWindow(host, SW_HIDE);
                                }
                                match resolve_page_url(&current_id) {
                                    Ok(url) => {
                                        set_error(None);
                                        let _ = webview.load_url(&url);
                                    }
                                    Err(error) => set_error(Some(error)),
                                }
                            }
                            let _ = webview.set_bounds(physical_rect(bounds.width, bounds.height));
                        }
                        if let Some((origin_x, origin_y)) = client_origin(app) {
                            let x = origin_x + bounds.x;
                            let y = origin_y + bounds.y;
                            last_position = (x, y);
                            place_host(host, app, x, y, bounds.width, bounds.height);
                        }
                    }
                    Command::Reload(id) => {
                        current_id = id;
                        page_ready = false;
                        PAGE_READY.store(false, Ordering::SeqCst);
                        host_visible = false;
                        unsafe {
                            ShowWindow(host, SW_HIDE);
                        }
                        if let Some(webview) = webview.as_ref() {
                            match resolve_page_url(&current_id) {
                                Ok(url) => {
                                    set_error(None);
                                    let _ = webview.load_url(&url);
                                }
                                Err(error) => set_error(Some(error)),
                            }
                        }
                    }
                    Command::Hide => {
                        visible = false;
                        host_visible = false;
                        unsafe {
                            ShowWindow(host, SW_HIDE);
                        }
                    }
                }
            }

            while unsafe { PeekMessageW(&mut message, std::ptr::null_mut(), 0, 0, PM_REMOVE) } != 0
            {
                unsafe {
                    TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }

            if !page_ready && PAGE_READY.load(Ordering::SeqCst) {
                page_ready = true;
            }
            let should_show = visible && page_ready;
            if should_show != host_visible {
                host_visible = should_show;
                unsafe {
                    ShowWindow(
                        host,
                        if should_show {
                            SW_SHOWNOACTIVATE
                        } else {
                            SW_HIDE
                        },
                    );
                }
            }

            if visible && last_follow.elapsed() >= Duration::from_millis(120) {
                last_follow = Instant::now();
                if let Some((origin_x, origin_y)) = client_origin(app) {
                    let next = (origin_x + bounds.x, origin_y + bounds.y);
                    if next != last_position {
                        last_position = next;
                        place_host(host, app, next.0, next.1, bounds.width, bounds.height);
                    }
                }
            }

            if !handled {
                thread::sleep(Duration::from_millis(8));
            }
        }
    }

    fn ensure_thread(app: isize, id: String, bounds: PixelBounds, visible: bool) {
        let first = CHANNEL.get().is_none();
        if first {
            let (sender, receiver) = mpsc::channel::<Command>();
            let _ = CHANNEL.set(sender);
            let run_id = id.clone();
            let run_bounds = bounds.clone();
            let spawned = thread::Builder::new()
                .name("lcscseektools-webview".to_string())
                .spawn(move || run(app, run_id, run_bounds, visible, receiver));
            if spawned.is_err() {
                set_error(Some(
                    "could not start the embedded browser thread".to_string(),
                ));
            }
            return;
        }
        if let Some(sender) = CHANNEL.get() {
            let _ = sender.send(Command::Show {
                id,
                bounds,
                visible,
            });
        }
    }

    pub fn show(window: &mut Window, id: &str, bounds: Bounds<Pixels>) -> Result<(), String> {
        let hwnd = app_hwnd(window)?;
        // The Preview page calls this on every render. Once the main window is
        // hidden behind the tray, GPUI can still render, and without this guard
        // the native browser window is shown again and left floating on the
        // desktop on its own — a large white rectangle with a heavy DWM shadow.
        if unsafe { IsWindowVisible(hwnd as *mut core::ffi::c_void) } == 0 {
            return Ok(());
        }
        let scale = window.scale_factor();
        let bounds = pixel_bounds(bounds, scale);
        ensure_thread(hwnd, id.to_string(), bounds, true);
        Ok(())
    }

    /// Warm WebView2 and the default preview while the user is still on
    /// another page, so the first visit to the Preview tab can show the
    /// already-loaded dialog instead of paying the cold-start cost there.
    pub fn preload(window: &mut Window, id: &str, bounds: Bounds<Pixels>) -> Result<(), String> {
        if CHANNEL.get().is_some() {
            return Ok(());
        }
        let hwnd = app_hwnd(window)?;
        let scale = window.scale_factor();
        let bounds = pixel_bounds(bounds, scale);
        ensure_thread(hwnd, id.to_string(), bounds, false);
        Ok(())
    }

    /// Loads the id again, the way the Preview tab's refresh button asks for.
    pub fn reload(id: &str) -> Result<(), String> {
        if let Some(sender) = CHANNEL.get() {
            let _ = sender.send(Command::Reload(id.to_string()));
        }
        Ok(())
    }

    pub fn hide() {
        if let Some(sender) = CHANNEL.get() {
            let _ = sender.send(Command::Hide);
        }
    }
}

#[cfg(not(windows))]
mod platform {
    use gpui_kit::{Bounds, Pixels, Window};

    pub fn show(_window: &mut Window, _id: &str, _bounds: Bounds<Pixels>) -> Result<(), String> {
        Err("The embedded web preview is available on Windows only.".to_string())
    }

    pub fn preload(_window: &mut Window, _id: &str, _bounds: Bounds<Pixels>) -> Result<(), String> {
        Err("The embedded web preview is available on Windows only.".to_string())
    }

    pub fn reload(_id: &str) -> Result<(), String> {
        Err("The embedded web preview is available on Windows only.".to_string())
    }

    pub fn hide() {}

    pub fn last_error() -> Option<String> {
        None
    }

    /// Nothing loads here, so the page must not wait for a preview that will
    /// never arrive; the platform error is the thing to show.
    pub fn is_ready() -> bool {
        true
    }
}

pub use platform::{hide, is_ready, last_error, preload, reload, show};
