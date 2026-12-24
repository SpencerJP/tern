//! The plugin window: our own child window, holding a WebView2.
//!
//! The web view is created just *after* `spawn` returns. Creating it pumps Windows messages, and
//! nice-plug holds an exclusive borrow during `spawn`; a parameter change arriving then would
//! panic inside the host.

use std::{
    borrow::Cow,
    cell::{Cell, RefCell},
    error::Error,
    net::{SocketAddr, TcpStream},
    num::NonZeroIsize,
    path::PathBuf,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
    time::Duration,
};

use nice_plug::prelude::*;
use nice_plug_core::{
    context::gui::GuiContext,
    editor::{
        EditorHandle, HostMethods, SpawnedEditor,
        dpi::{LogicalSize, NativeSize, Size},
    },
};
use serde::Deserialize;
use windows::{
    Win32::{
        Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM},
        Graphics::Gdi::CreateSolidBrush,
        System::DataExchange::COPYDATASTRUCT,
        System::LibraryLoader::{
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            GetModuleHandleExW,
        },
        UI::{
            HiDpi::{GetDpiForSystem, GetDpiForWindow},
            Input::KeyboardAndMouse::SetFocus,
            WindowsAndMessaging::*,
        },
    },
    core::{PCWSTR, w},
};
use wry::{
    Rect, WebContext, WebView, WebViewBuilder,
    http::Response,
    raw_window_handle::{
        HandleError, HasWindowHandle, RawWindowHandle, Win32WindowHandle, WindowHandle,
    },
};

use crate::{
    product,
    remote::{ContextSlot, LazyServer, lock},
};

include!(concat!(env!("OUT_DIR"), "/assets.rs"));

const DEFAULT_SIZE: (u32, u32) = (900, 560);
const MIN_SIZE: (f32, f32) = (600.0, 380.0);
const WM_CREATE_WEBVIEW: u32 = WM_APP + 1;

pub struct TernEditor {
    server: Arc<LazyServer>,
    context: ContextSlot,
    /// Physical pixels. Shared with the open window, and remembered after it closes.
    size: Arc<SharedSize>,
}

struct SharedSize {
    width: AtomicU32,
    height: AtomicU32,
}

impl SharedSize {
    fn get(&self) -> NativeSize<u32> {
        let load = |v: &AtomicU32| v.load(Ordering::Relaxed);
        NativeSize::new(load(&self.width), load(&self.height))
    }

    fn set(&self, size: NativeSize<u32>) {
        self.width.store(size.width, Ordering::Relaxed);
        self.height.store(size.height, Ordering::Relaxed);
    }
}

impl TernEditor {
    pub fn new(server: Arc<LazyServer>, context: ContextSlot) -> Self {
        // SAFETY: no preconditions.
        let scale = unsafe { GetDpiForSystem() } as f32 / 96.0;
        let scaled = |v: u32| AtomicU32::new((v as f32 * scale) as u32);
        let size = Arc::new(SharedSize {
            width: scaled(DEFAULT_SIZE.0),
            height: scaled(DEFAULT_SIZE.1),
        });
        Self {
            server,
            context,
            size,
        }
    }
}

impl Editor for TernEditor {
    type Handle = TernHandle;

    fn spawn(
        &self,
        parent: Option<ParentWindowHandle>,
        _wait_for_parent: bool,
        _fallback_scale_factor: Option<f64>,
        gui_context: GuiContext,
        host: Option<HostMethods>,
    ) -> Result<SpawnedEditor<TernHandle>, Box<dyn Error>> {
        let Some(ParentWindowHandle::Win32Hwnd(parent)) = parent else {
            return Err("Tern needs a Windows parent window".into());
        };
        *lock(&self.context) = Some(gui_context);
        let state = Rc::new(State {
            hwnd: Cell::new(HWND::default()),
            host_parent: HWND(parent.get() as *mut _),
            view: RefCell::new(None),
            url: self.server.url(),
            host: RefCell::new(host),
        });
        let window = TernWindow::create(state, self.size.get())?;
        let size = self.size.clone();
        Ok(SpawnedEditor {
            handle: TernHandle { size },
            window,
        })
    }

    fn size(&self) -> NativeSize<u32> {
        self.size.get()
    }

    fn resize_hint(&self) -> ResizeHint {
        ResizeHint::resizable().with_min_logical_size(LogicalSize {
            width: MIN_SIZE.0,
            height: MIN_SIZE.1,
        })
    }
}

pub struct TernHandle {
    size: Arc<SharedSize>,
}

impl EditorHandle for TernHandle {
    type Window = TernWindow;
    type Error = WindowError;

    fn run_until_closed(_: TernWindow) -> Result<(), WindowError> {
        Err(WindowError("standalone mode is not supported".into()))
    }

    fn set_parent(&self, _: ParentWindowHandle, _: &TernWindow) -> Result<(), WindowError> {
        Err(WindowError("the window already has a parent".into()))
    }

    fn show(&self, window: &TernWindow) -> Result<(), WindowError> {
        window.show(SW_SHOWNA);
        Ok(())
    }

    fn hide(&self, window: &TernWindow) -> Result<(), WindowError> {
        window.show(SW_HIDE);
        Ok(())
    }

    fn set_size(&self, size: NativeSize<u32>, window: &TernWindow) -> Result<(), WindowError> {
        window.resize(size)?;
        self.size.set(size);
        Ok(())
    }

    fn host_main_thread_callback(&self, _: &TernWindow) {}

    // The page gets values from the control server, so these need no work.
    fn param_value_changed(&self, _: &str, _: f32) {}
    fn param_modulation_changed(&self, _: &str, _: f32) {}
}

#[derive(Debug)]
pub struct WindowError(String);

impl Error for WindowError {}

impl std::fmt::Display for WindowError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<windows::core::Error> for WindowError {
    fn from(error: windows::core::Error) -> Self {
        Self(error.to_string())
    }
}

struct State {
    hwnd: Cell<HWND>,
    host_parent: HWND,
    view: RefCell<Option<View>>,
    url: Option<String>,
    host: RefCell<Option<HostMethods>>,
}

/// Fields drop in order: the view must go before its context.
struct View {
    webview: WebView,
    _context: WebContext,
}

pub struct TernWindow {
    state: Rc<State>,
}

impl TernWindow {
    fn create(state: Rc<State>, size: NativeSize<u32>) -> Result<Self, WindowError> {
        let instance = register_class()?;
        // The window owns one reference to the state, released in WM_NCDESTROY.
        let raw = Rc::into_raw(state.clone());
        // SAFETY: the class is registered, and `raw` stays valid until WM_NCDESTROY.
        let created = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                PCWSTR(class_name().as_ptr()),
                w!("Tern"),
                WS_CHILD | WS_CLIPCHILDREN | WS_CLIPSIBLINGS,
                0,
                0,
                size.width as i32,
                size.height as i32,
                Some(state.host_parent),
                None,
                Some(instance),
                Some(raw.cast()),
            )
        };
        let hwnd = match created {
            Ok(hwnd) => hwnd,
            Err(error) => {
                // SAFETY: creation failed before WM_NCCREATE stored the pointer, so it is ours.
                drop(unsafe { Rc::from_raw(raw) });
                return Err(error.into());
            }
        };
        state.hwnd.set(hwnd);
        let window = Self { state };
        // SAFETY: `hwnd` is valid.
        unsafe { PostMessageW(Some(hwnd), WM_CREATE_WEBVIEW, WPARAM(0), LPARAM(0))? };
        Ok(window)
    }

    fn show(&self, command: SHOW_WINDOW_CMD) {
        // SAFETY: `hwnd` is valid while `self` exists.
        let _ = unsafe { ShowWindow(self.state.hwnd.get(), command) };
    }

    fn resize(&self, size: NativeSize<u32>) -> Result<(), WindowError> {
        let (width, height) = (size.width as i32, size.height as i32);
        let flags = SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE;
        // SAFETY: `hwnd` is valid while `self` exists. WM_SIZE then resizes the web view.
        unsafe { SetWindowPos(self.state.hwnd.get(), None, 0, 0, width, height, flags)? };
        Ok(())
    }
}

impl Drop for TernWindow {
    fn drop(&mut self) {
        // Release the browser while its window still exists.
        let view = self.state.view.borrow_mut().take();
        drop(view);
        self.state.host.borrow_mut().take();
        // SAFETY: we created this window, on this thread.
        let _ = unsafe { DestroyWindow(self.state.hwnd.replace(HWND::default())) };
    }
}

/// Includes this DLL's address, so Tern and Tern Dev never share a class: the class would point
/// at code in whichever DLL registered it first.
fn class_name() -> Vec<u16> {
    let name = format!("TernView-{:x}", window_proc as *const () as usize);
    name.encode_utf16().chain([0]).collect()
}

fn register_class() -> Result<HINSTANCE, WindowError> {
    let mut module = Default::default();
    let flags =
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
    let address = PCWSTR(window_proc as *const () as *const u16);
    let name = class_name();
    // SAFETY: `address` is inside this DLL and `name` outlives both calls.
    unsafe {
        GetModuleHandleExW(flags, address, &mut module)?;
        let instance = HINSTANCE(module.0);
        let mut existing = WNDCLASSW::default();
        if GetClassInfoW(Some(instance), PCWSTR(name.as_ptr()), &mut existing).is_err() {
            let class = WNDCLASSW {
                lpfnWndProc: Some(window_proc),
                hInstance: instance,
                // The page's background. Never deleted: the class lives as long as the DLL.
                hbrBackground: CreateSolidBrush(COLORREF(0x001B_1614)),
                lpszClassName: PCWSTR(name.as_ptr()),
                ..Default::default()
            };
            if RegisterClassW(&class) == 0 {
                return Err(windows::core::Error::from_thread().into());
            }
        }
        Ok(instance)
    }
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: the user data is null or the pointer stored in WM_NCCREATE, which stays valid until
    // WM_NCDESTROY. Everything runs on the window's own thread.
    unsafe {
        if message == WM_NCCREATE {
            let create = &*(lparam.0 as *const CREATESTRUCTW);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, create.lpCreateParams as isize);
            return DefWindowProcW(hwnd, message, wparam, lparam);
        }
        let raw = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const State;
        if raw.is_null() {
            return DefWindowProcW(hwnd, message, wparam, lparam);
        }
        if message == WM_NCDESTROY {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            drop(Rc::from_raw(raw));
            return DefWindowProcW(hwnd, message, wparam, lparam);
        }
        // Hold our own reference: creating the web view can run code that closes the window.
        Rc::increment_strong_count(raw);
        let state = Rc::from_raw(raw);
        match message {
            WM_CREATE_WEBVIEW => state.create_view(hwnd),
            WM_SIZE => state.fit_view(hwnd),
            // Debug builds only, so a released plugin never runs a script it is sent.
            WM_COPYDATA if cfg!(debug_assertions) => state.run_test_script(hwnd, lparam),
            _ => return DefWindowProcW(hwnd, message, wparam, lparam),
        }
        LRESULT(0)
    }
}

struct Parent(NonZeroIsize);

impl HasWindowHandle for Parent {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let raw = RawWindowHandle::Win32(Win32WindowHandle::new(self.0));
        // SAFETY: only used while the window exists.
        Ok(unsafe { WindowHandle::borrow_raw(raw) })
    }
}

/// Messages from the page that are about the window, not the synth.
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum PageMessage {
    /// A key the page has no use for.
    Key {
        code: u16,
        down: bool,
    },
    /// The page no longer needs the keyboard.
    Blur,
    Resize {
        width: f64,
        height: f64,
    },
}

impl State {
    fn create_view(self: &Rc<Self>, hwnd: HWND) {
        let built = self.build_view(hwnd);
        // The host may have closed the window while the browser was starting.
        if self.hwnd.get() != hwnd {
            return;
        }
        match built {
            Ok(view) => {
                *self.view.borrow_mut() = Some(view);
                self.fit_view(hwnd);
            }
            Err(error) => nice_error!("could not create the web view: {error}"),
        }
    }

    fn build_view(self: &Rc<Self>, hwnd: HWND) -> Result<View, Box<dyn Error>> {
        let parent = Parent(NonZeroIsize::new(hwnd.0 as isize).ok_or("no window")?);
        let mut context = WebContext::new(Some(data_dir()?));
        let page = serde_json::json!({
            "url": self.url,
            "product": product::NAME,
            "branch": product::BRANCH,
            "commit": product::COMMIT,
        });
        let state = Rc::downgrade(self);
        let builder = WebViewBuilder::new_with_web_context(&mut context)
            .with_initialization_script(format!("window.__TERN__ = {page};"))
            .with_background_color((20, 22, 27, 255))
            // Starting the browser takes a second or two, and the library's own window for it is
            // never painted meanwhile: a host shows that as white. So it stays hidden until the
            // browser is there, leaving ours to be seen.
            .with_visible(false)
            .with_focused(false)
            .with_hotkeys_zoom(false)
            .with_devtools(product::DEV)
            .with_bounds(client_rect(hwnd)?)
            .with_custom_protocol("tern".into(), |_, request| asset(request.uri().path()))
            .with_ipc_handler(move |request| {
                if let (Some(state), Ok(message)) =
                    (state.upgrade(), serde_json::from_str(request.body()))
                {
                    state.on_message(message);
                }
            });
        let builder = if product::DEV && !vite_is_running() {
            builder.with_html(waiting_page())
        } else if product::DEV {
            builder.with_url(vite_url())
        } else {
            builder.with_url("tern://localhost/index.html")
        };
        let webview = builder.build_as_child(&parent)?;
        webview.set_visible(true)?;
        Ok(View {
            webview,
            _context: context,
        })
    }

    fn fit_view(&self, hwnd: HWND) {
        // `try_borrow`: a resize can arrive while the view is being dropped.
        let Ok(view) = self.view.try_borrow() else {
            return;
        };
        if let (Some(view), Ok(bounds)) = (view.as_ref(), client_rect(hwnd)) {
            let _ = view.webview.set_bounds(bounds);
        }
    }

    fn on_message(&self, message: PageMessage) {
        let hwnd = self.hwnd.get();
        if hwnd.is_invalid() {
            return;
        }
        match message {
            PageMessage::Blur => self.focus_host(),
            PageMessage::Key { code, down } => self.forward_key(code, down),
            PageMessage::Resize { width, height } => {
                // SAFETY: `hwnd` is valid, checked above.
                let scale = unsafe { GetDpiForWindow(hwnd) } as f64 / 96.0;
                let size = Size::Logical(LogicalSize { width, height });
                if let Some(host) = self.host.borrow_mut().as_mut() {
                    let _ = host.callbacks.request_resize(size, scale);
                }
            }
        }
    }

    /// For `tern-test-host`: runs the JavaScript it sends, and puts the result (as JSON) in this
    /// window's title, where it can read it.
    ///
    /// # Safety
    /// `lparam` must come from a `WM_COPYDATA` message.
    unsafe fn run_test_script(&self, hwnd: HWND, lparam: LPARAM) {
        // SAFETY: Windows keeps the structure and its bytes alive while the message is handled.
        let script = unsafe {
            let data = &*(lparam.0 as *const COPYDATASTRUCT);
            std::slice::from_raw_parts(data.lpData as *const u8, data.cbData as usize)
        };
        let window = hwnd.0 as isize;
        if let (Ok(view), Ok(script)) = (self.view.try_borrow(), std::str::from_utf8(script))
            && let Some(view) = view.as_ref()
        {
            let _ = view
                .webview
                .evaluate_script_with_callback(script, move |result| {
                    let title: Vec<u16> = result.encode_utf16().chain([0]).collect();
                    let hwnd = HWND(window as *mut _);
                    // SAFETY: a stale handle only causes an error.
                    let _ = unsafe { SetWindowTextW(hwnd, PCWSTR(title.as_ptr())) };
                });
        }
    }

    fn focus_host(&self) {
        // SAFETY: the host keeps its window alive while the editor is attached.
        unsafe {
            let _ = SetFocus(Some(GetAncestor(self.host_parent, GA_ROOT)));
        }
    }

    /// Passes a key on to the host, e.g. Space to start playback.
    fn forward_key(&self, code: u16, down: bool) {
        // SAFETY: plain window queries and a posted message; stale handles only cause an error.
        unsafe {
            let root = GetAncestor(self.host_parent, GA_ROOT);
            let main = GetWindow(root, GW_OWNER).unwrap_or(root);
            let message = if down { WM_KEYDOWN } else { WM_KEYUP };
            // Repeat count 1; bits 30 and 31 mark a release.
            let details = if down { 1 } else { 0xC000_0001 };
            let _ = PostMessageW(Some(main), message, WPARAM(code.into()), LPARAM(details));
        }
    }
}

fn client_rect(hwnd: HWND) -> Result<Rect, windows::core::Error> {
    let mut rect = Default::default();
    // SAFETY: `rect` is a valid out-pointer.
    unsafe { GetClientRect(hwnd, &mut rect)? };
    Ok(Rect {
        position: wry::dpi::PhysicalPosition::new(0, 0).into(),
        size: wry::dpi::PhysicalSize::new(rect.right, rect.bottom).into(),
    })
}

/// WebView2 would otherwise try to write next to Live's own program files.
fn data_dir() -> Result<PathBuf, Box<dyn Error>> {
    let home = std::env::var_os("USERPROFILE").ok_or("no home directory")?;
    Ok(PathBuf::from(home).join(".tern").join("webview2"))
}

fn vite_url() -> String {
    format!("http://127.0.0.1:{}/", product::VITE_PORT)
}

fn vite_is_running() -> bool {
    let Ok(port) = product::VITE_PORT.parse() else {
        return false;
    };
    let address = SocketAddr::from(([127, 0, 0, 1], port));
    TcpStream::connect_timeout(&address, Duration::from_millis(150)).is_ok()
}

/// Shown when the dev server is off. Loads the real UI as soon as it starts.
fn waiting_page() -> String {
    let url = vite_url();
    format!(
        "<body style='background:#14161b;color:#d7dae0;font:15px system-ui;padding:32px'>\
         <h3>The UI dev server is not running</h3>\
         <p>Start it in {}:</p><pre>cargo xtask ui</pre>\
         <p>This page continues by itself.</p>\
         <script>setInterval(() => fetch('{url}', {{mode: 'no-cors'}})\
         .then(() => location.replace('{url}')).catch(() => {{}}), 1000)</script>",
        product::WORKTREE
    )
}

fn asset(path: &str) -> Response<Cow<'static, [u8]>> {
    let name = path.trim_start_matches('/');
    let mime = match name.rsplit('.').next() {
        Some("html") => "text/html",
        Some("js") => "text/javascript",
        Some("css") => "text/css",
        Some("svg") => "image/svg+xml",
        Some("woff2") => "font/woff2",
        _ => "application/octet-stream",
    };
    let found = ASSETS.iter().find(|(asset, _)| *asset == name);
    let (status, body) = match found {
        Some((_, bytes)) => (200, *bytes),
        None => (404, &b"not found"[..]),
    };
    Response::builder()
        .status(status)
        .header("content-type", mime)
        .body(Cow::Borrowed(body))
        .expect("the response parts are constant")
}
