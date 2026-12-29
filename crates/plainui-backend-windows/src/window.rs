//! Minimal top-level Win32 window hosting for backend surfaces.
//!
//! Deliberately thin: class registration, creation, a non-blocking message
//! pump step, DPI and client-size queries, and destruction on drop. Surface
//! paint/input behaviour is layered on by the calls that need it; this type
//! only guarantees a real HWND with a working pump.

use std::sync::OnceLock;
use windows::Win32::Foundation::GetLastError;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetClientRect, GetMessageW,
    PeekMessageW, PostQuitMessage, RegisterClassW, TranslateMessage, WM_DESTROY, WM_QUIT,
    WNDCLASSW, WS_OVERLAPPEDWINDOW,
};
use windows::core::{HSTRING, Result};

const WINDOW_CLASS: &str = "PlainUiBackendWindow";

fn ensure_class_registered() -> Result<()> {
    static REGISTERED: OnceLock<Result<()>> = OnceLock::new();
    REGISTERED
        .get_or_init(|| {
            let class_name = HSTRING::from(WINDOW_CLASS);
            let wc = WNDCLASSW {
                lpfnWndProc: Some(wndproc),
                lpszClassName: windows::core::PCWSTR(class_name.as_ptr()),
                ..Default::default()
            };
            // SAFETY: `wc` is fully initialised above and the class name
            // buffer outlives the call. RegisterClassW copies the name and
            // the procedure pointer into the process-wide class table.
            let result = unsafe { RegisterClassW(std::ptr::addr_of!(wc)) };
            if result == 0 {
                // ERROR_CLASS_ALREADY_EXISTS (1410): another registration
                // won the race; the class is usable.
                // SAFETY: GetLastError takes no pointers.
                if unsafe { GetLastError() }.0 == 1410 {
                    return Ok(());
                }
                return Err(windows::core::Error::from_thread());
            }
            Ok(())
        })
        .clone()
}

/// Default procedure: quit plumbing only. Surfaces that need paint/input
/// behaviour subclass by installing their own procedure in a later layer;
/// for now every backend window shares this one.
unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == WM_DESTROY {
        // SAFETY: PostQuitMessage takes no pointers and is valid on any thread
        // that owns the window's message queue.
        unsafe { PostQuitMessage(0) };
        return LRESULT(0);
    }
    // SAFETY: DefWindowProcW accepts any window message verbatim.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

/// A created top-level window. The window is hidden until `show` is called;
/// dropping the handle destroys the window.
pub struct NativeWindow {
    hwnd: HWND,
}

impl NativeWindow {
    pub fn new(title: &str, width_px: i32, height_px: i32) -> Result<Self> {
        ensure_class_registered()?;
        let class_name = HSTRING::from(WINDOW_CLASS);
        let window_title = HSTRING::from(title);
        // SAFETY: all string arguments are NUL-terminated HSTRING buffers
        // owned for the duration of the call; sizes are positive extents.
        let hwnd = unsafe {
            CreateWindowExW(
                windows::Win32::UI::WindowsAndMessaging::WINDOW_EX_STYLE::default(),
                &class_name,
                &window_title,
                WS_OVERLAPPEDWINDOW,
                0,
                0,
                width_px.max(1),
                height_px.max(1),
                None,
                None,
                None,
                None,
            )?
        };
        Ok(Self { hwnd })
    }

    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }

    /// Shows the window. Returns whether it had been visible before.
    pub fn show(&self) -> bool {
        use windows::Win32::UI::WindowsAndMessaging::{SW_SHOW, ShowWindow};
        // SAFETY: `self.hwnd` is a live window owned by this handle.
        unsafe { ShowWindow(self.hwnd, SW_SHOW).as_bool() }
    }

    /// Per-monitor DPI of the window (96 at 100% scaling).
    pub fn dpi(&self) -> u32 {
        // SAFETY: `self.hwnd` is a live window owned by this handle.
        unsafe { GetDpiForWindow(self.hwnd) }
    }

    /// Client area size in physical pixels.
    pub fn client_size_px(&self) -> (i32, i32) {
        let mut rect = windows::Win32::Foundation::RECT::default();
        // SAFETY: `rect` is a valid out-pointer and the HWND is live.
        let ok = unsafe { GetClientRect(self.hwnd, std::ptr::addr_of_mut!(rect)) };
        if ok.is_err() {
            return (0, 0);
        }
        (rect.right - rect.left, rect.bottom - rect.top)
    }

    /// Dispatches one queued message. Returns `false` once WM_QUIT has been
    /// received (the pump should stop), `true` otherwise. Never blocks.
    pub fn pump_once(&self) -> bool {
        let mut msg = windows::Win32::UI::WindowsAndMessaging::MSG::default();
        // SAFETY: `msg` is a valid out-pointer; all fields are POD. The
        // HWND filter is null (all windows on this thread) because surfaces
        // pump their own thread's queue.
        let got = unsafe {
            PeekMessageW(
                std::ptr::addr_of_mut!(msg),
                None,
                0,
                0,
                windows::Win32::UI::WindowsAndMessaging::PM_REMOVE,
            )
        };
        if got.as_bool() {
            if msg.message == WM_QUIT {
                return false;
            }
            // SAFETY: `msg` came from PeekMessageW and is only read here.
            unsafe {
                let _translated = TranslateMessage(std::ptr::addr_of!(msg)).as_bool();
                DispatchMessageW(std::ptr::addr_of!(msg));
            }
        }
        true
    }

    /// Posts WM_QUIT to this thread's queue; the next `pump_once` returns
    /// `false`.
    pub fn post_quit(&self) {
        // SAFETY: PostQuitMessage takes no pointers.
        unsafe { PostQuitMessage(0) };
    }

    /// Blocks in GetMessageW until WM_QUIT. Provided for the eventual
    /// surface loop; tests use `pump_once` to stay deterministic.
    pub fn run_until_quit(&self) {
        let mut msg = windows::Win32::UI::WindowsAndMessaging::MSG::default();
        loop {
            // SAFETY: `msg` is a valid out-pointer for the blocking poll.
            let got = unsafe { GetMessageW(std::ptr::addr_of_mut!(msg), None, 0, 0) };
            if got.0 <= 0 {
                break;
            }
            if msg.message == WM_QUIT {
                break;
            }
            // SAFETY: `msg` came from GetMessageW and is only read here.
            unsafe {
                let _translated = TranslateMessage(std::ptr::addr_of!(msg)).as_bool();
                DispatchMessageW(std::ptr::addr_of!(msg));
            }
        }
    }
}

impl Drop for NativeWindow {
    fn drop(&mut self) {
        if !self.hwnd.is_invalid() {
            // SAFETY: the HWND is owned by this handle and destroyed once.
            // A failed destroy during teardown has no useful recovery.
            unsafe {
                drop(DestroyWindow(self.hwnd));
            }
            self.hwnd = HWND::default();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_window_with_positive_dpi_and_client_size() -> Result<()> {
        let window = NativeWindow::new("backend-test", 320, 200)?;
        assert!(!window.hwnd().is_invalid());
        assert!(window.dpi() >= 96, "dpi={}", window.dpi());
        let (w, h) = window.client_size_px();
        assert!(w > 0 && h > 0, "client={w}x{h}");
        Ok(())
    }

    #[test]
    fn pump_reports_quit_after_post() -> Result<()> {
        let window = NativeWindow::new("backend-test-pump", 64, 64)?;
        assert!(window.pump_once());
        window.post_quit();
        // Drain until the quit message is observed (bounded).
        let mut alive = true;
        for _ in 0..16 {
            if !window.pump_once() {
                alive = false;
                break;
            }
        }
        assert!(!alive, "pump_once never surfaced WM_QUIT");
        Ok(())
    }
}
