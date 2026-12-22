//! The window that stands in for Live's plugin window. It is kept off screen.

use std::{
    cell::Cell,
    thread,
    time::{Duration, Instant},
};

use vst3::{Class, ComWrapper, Steinberg::*};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
        System::DataExchange::COPYDATASTRUCT,
        UI::WindowsAndMessaging::*,
    },
    core::w,
};

use crate::plugin::Result;

pub const TIMEOUT: Duration = Duration::from_secs(20);

thread_local! {
    /// Set when the host window receives Space, which is how Live would start playback.
    static SPACE: Cell<bool> = const { Cell::new(false) };
}

pub fn take_space() -> bool {
    SPACE.replace(false)
}

pub fn pump() {
    let mut message = MSG::default();
    // SAFETY: a standard non-blocking message loop.
    unsafe {
        while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}

pub fn pump_for(time: Duration) {
    let end = Instant::now() + time;
    while Instant::now() < end {
        pump();
        thread::sleep(Duration::from_millis(2));
    }
}

/// Runs blocking work on another thread while this one stays responsive, as a host's does.
pub fn pumping<T: Send>(work: impl FnOnce() -> T + Send) -> T {
    thread::scope(|scope| {
        let worker = scope.spawn(work);
        while !worker.is_finished() {
            pump();
            thread::sleep(Duration::from_millis(2));
        }
        pump();
        worker.join().expect("the worker thread panicked")
    })
}

pub fn wait_until(what: &str, mut done: impl FnMut() -> bool) -> Result {
    let start = Instant::now();
    while !done() {
        if start.elapsed() > TIMEOUT {
            return Err(format!("timed out waiting for {what}"));
        }
        pump_for(Duration::from_millis(20));
    }
    Ok(())
}

unsafe extern "system" fn procedure(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == WM_KEYDOWN && wparam.0 == 32 {
        SPACE.set(true);
    }
    // SAFETY: forwarding the arguments we were given.
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}

pub struct HostWindow(pub HWND);

impl HostWindow {
    pub fn new(width: i32, height: i32) -> Result<Self> {
        let class = WNDCLASSW {
            lpfnWndProc: Some(procedure),
            lpszClassName: w!("TernTestHost"),
            ..Default::default()
        };
        // SAFETY: the class name and procedure are valid for the life of the process.
        unsafe {
            // Fails harmlessly after the first time: the class already exists.
            RegisterClassW(&class);
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                w!("TernTestHost"),
                w!("Tern test host"),
                WS_POPUP | WS_CLIPCHILDREN,
                -20_000,
                -20_000,
                width,
                height,
                None,
                None,
                None,
                None,
            )
            .map_err(|e| e.to_string())?;
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            Ok(Self(hwnd))
        }
    }

    pub fn resize(&self, width: i32, height: i32) {
        let flags = SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE;
        // SAFETY: we own the window.
        let _ = unsafe { SetWindowPos(self.0, None, 0, 0, width, height, flags) };
    }

    /// The size of the plugin's child window, if there is one.
    pub fn child_size(&self) -> Option<(i32, i32)> {
        let mut rect = RECT::default();
        // SAFETY: valid window and out-pointer.
        unsafe {
            let child = GetWindow(self.0, GW_CHILD).ok()?;
            GetClientRect(child, &mut rect).ok()?;
        }
        Some((rect.right, rect.bottom))
    }
}

impl Drop for HostWindow {
    fn drop(&mut self) {
        // SAFETY: we own the window.
        let _ = unsafe { DestroyWindow(self.0) };
        pump();
    }
}

impl HostWindow {
    /// Runs JavaScript in the plugin's page (debug builds of the plugin only) and returns the
    /// result as JSON. Empty while the page is not ready.
    pub fn eval(&self, script: &str) -> Result<String> {
        // SAFETY: `script` outlives the synchronous send, and the child is checked by the call.
        unsafe {
            let child = GetWindow(self.0, GW_CHILD).map_err(|_| "there is no plugin window")?;
            let _ = SetWindowTextW(child, w!(""));
            let data = COPYDATASTRUCT {
                dwData: 0,
                cbData: script.len() as u32,
                lpData: script.as_ptr() as *mut _,
            };
            let data = LPARAM(&data as *const _ as isize);
            SendMessageW(child, WM_COPYDATA, Some(WPARAM(0)), Some(data));
            let end = Instant::now() + Duration::from_secs(1);
            let mut text = [0u16; 512];
            while Instant::now() < end {
                pump_for(Duration::from_millis(10));
                let length = GetWindowTextW(child, &mut text);
                if length > 0 {
                    return Ok(String::from_utf16_lossy(&text[..length as usize]));
                }
            }
        }
        Ok(String::new())
    }
}

/// Grants the plugin's resize requests, the way hosts do: by calling `onSize` straight back.
#[derive(Default)]
pub struct Frame {
    pub requested: Cell<Option<(i32, i32)>>,
}

impl Class for Frame {
    type Interfaces = (IPlugFrame,);
}

impl IPlugFrameTrait for Frame {
    unsafe fn resizeView(&self, view: *mut IPlugView, size: *mut ViewRect) -> tresult {
        // SAFETY: the plugin passes itself and a valid rectangle.
        unsafe {
            let rect = *size;
            self.requested
                .set(Some((rect.right - rect.left, rect.bottom - rect.top)));
            if let Some(view) = vst3::ComRef::from_raw(view) {
                view.onSize(size);
            }
        }
        kResultOk
    }
}

pub fn frame() -> ComWrapper<Frame> {
    ComWrapper::new(Frame::default())
}
