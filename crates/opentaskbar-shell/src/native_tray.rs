//! Locates Explorer's taskbar and secondary trays without ever mistaking a
//! fake `Shell_TrayWnd` (ours, another OpenTaskbar's or a test's) for the real
//! thing: only trays owned by the shell's own process count.
//!
//! Every returned handle is wrapped in a re-validated lease: a candidate can be
//! destroyed and its HWND recycled between `FindWindowExW` and the PID query, so
//! recovery code must verify liveness and ownership immediately before acting.
//! Creating a live tray host stays behind `enable_live_tray_host` (default off);
//! this module only *finds and leases* windows, it never creates one.
#![allow(clippy::borrow_as_ptr)] // windows-rs out-params intentionally take `&mut`/`&` receivers

use windows_sys::Win32::Foundation::{HWND, LPARAM, RECT};
use windows_sys::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONULL, MONITORINFO, MonitorFromWindow,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, FindWindowExW, GetClassNameW, GetShellWindow, GetWindowRect,
    GetWindowThreadProcessId, IsWindow, IsWindowVisible,
};

const TRAY_WINDOW_CLASS: &str = "Shell_TrayWnd";
const SECONDARY_TRAY_WINDOW_CLASS: &str = "Shell_SecondaryTrayWnd";

use opentaskbar_core::wide;

fn process_id(hwnd: HWND) -> u32 {
    let mut pid = 0u32;
    // SAFETY: querying the PID of a live window handle.
    unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
    pid
}

fn class_name(hwnd: HWND) -> String {
    let mut buffer = [0u16; 64];
    // SAFETY: bounded UTF-16 buffer with explicit length.
    let length = unsafe { GetClassNameW(hwnd, buffer.as_mut_ptr(), buffer.len() as i32) };
    if length <= 0 {
        return String::new();
    }
    String::from_utf16_lossy(&buffer[..length as usize])
}

/// The shell's process (Explorer), or 0 while no shell runs.
fn shell_process_id() -> u32 {
    // SAFETY: no arguments; returns the shell's desktop window or null.
    let shell = unsafe { GetShellWindow() };
    if shell.is_null() {
        0
    } else {
        process_id(shell)
    }
}

/// Whether a tray window of process `pid` belongs to the shell. Other processes
/// can register `Shell_TrayWnd` too (a tray spy, a test, a second dock), and
/// sending AppBar or show/hide calls to theirs would desync Explorer's state.
#[must_use]
pub const fn is_shell_owned(pid: u32, shell_pid: u32) -> bool {
    pid != 0 && pid == shell_pid
}

/// True when `class` is a real Explorer tray class (primary or secondary),
/// compared case-insensitively the way window-class registration works.
fn is_tray_class(class: &str) -> bool {
    class.eq_ignore_ascii_case(TRAY_WINDOW_CLASS)
        || class.eq_ignore_ascii_case(SECONDARY_TRAY_WINDOW_CLASS)
}

/// A validated handle to a tray window owned by the shell (never by us).
#[derive(Clone, Copy, Debug)]
pub struct TaskbarLease {
    pub hwnd: usize,
    pub pid: u32,
}

impl TaskbarLease {
    /// Re-validates liveness, ownership **and window class**. False means the
    /// HWND was recycled (possibly reused by another window of the same shell
    /// process, which a PID check alone cannot tell apart) or destroyed, so
    /// callers must discard it and re-discover the taskbar.
    pub fn is_valid(&self) -> bool {
        if self.hwnd == 0 || self.pid == 0 || self.pid == std::process::id() {
            return false;
        }
        let hwnd = self.hwnd as HWND;
        // SAFETY: HWND came from an earlier validated enumeration.
        let alive = unsafe { IsWindow(hwnd) != 0 && process_id(hwnd) == self.pid };
        alive && is_shell_owned(self.pid, shell_process_id()) && is_tray_class(&class_name(hwnd))
    }

    /// Like [`Self::is_valid`], but additionally requires the *primary* tray
    /// class. Restore verification acts on this lease over several rounds, so
    /// a recycled HWND that now hosts any other window must fail here even
    /// when the new window belongs to the same Explorer process.
    pub fn is_valid_primary(&self) -> bool {
        self.is_valid() && class_name(self.hwnd as HWND).eq_ignore_ascii_case(TRAY_WINDOW_CLASS)
    }

    pub fn capture(hwnd: HWND) -> Option<Self> {
        if hwnd.is_null() {
            return None;
        }
        let pid = process_id(hwnd);
        let lease = Self {
            hwnd: hwnd as usize,
            pid,
        };
        lease.is_valid().then_some(lease)
    }
}

/// Whether a leased tray is actually presented to the user.
///
/// `IsWindowVisible` alone reports a taskbar that is DWM-cloaked (fullscreen
/// app, virtual desktop) or parked off its monitor as restored. Restore
/// verification uses this stronger observation so a visible-but-unusable
/// taskbar never authorizes deleting the journal or disarming the watchdog.
pub fn tray_is_presented(lease: &TaskbarLease) -> bool {
    if !lease.is_valid() {
        return false;
    }
    let hwnd = lease.hwnd as HWND;
    let mut rect = RECT::default();
    let mut cloaked = 0u32;
    // SAFETY: the lease was just revalidated; each call only writes to local values.
    unsafe {
        if IsWindowVisible(hwnd) == 0 || GetWindowRect(hwnd, &raw mut rect) == 0 {
            return false;
        }
        let cloak_query = DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED as u32,
            (&raw mut cloaked).cast(),
            size_of::<u32>() as u32,
        );
        if cloak_query != 0 || cloaked != 0 {
            return false;
        }
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONULL);
        if monitor.is_null() {
            return false;
        }
        let mut info: MONITORINFO = std::mem::zeroed();
        info.cbSize = size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(monitor, &raw mut info) == 0 {
            return false;
        }
        let bounds = info.rcMonitor;
        // A non-empty rect must still intersect the display it belongs to:
        // Explorer sometimes parks a hidden tray outside every monitor.
        rect.right > rect.left
            && rect.bottom > rect.top
            && rect.right > bounds.left
            && rect.left < bounds.right
            && rect.bottom > bounds.top
            && rect.top < bounds.bottom
    }
}

/// The primary tray can be visible while Explorer's Start or task-list child
/// remains hidden. Remember only children that were visible before takeover.
pub const START_CONTENT: u32 = 1;
pub const TASK_LIST_CONTENT: u32 = 2;
pub const TASK_BAND_CONTENT: u32 = 4;
pub const XAML_START_CONTENT: u32 = 8;

#[must_use]
pub const fn content_is_ready_for_replacement(content: u32) -> bool {
    content & (START_CONTENT | XAML_START_CONTENT) != 0
        && content & (TASK_LIST_CONTENT | TASK_BAND_CONTENT) != 0
}

#[must_use]
pub const fn content_is_restored(expected: u32, visible: Option<u32>) -> bool {
    match visible {
        Some(visible) => {
            // Explorer can switch between classic and XAML Start after a restart.
            // Both representations are independently verified before setting their bit.
            let required = expected & !(START_CONTENT | XAML_START_CONTENT);
            content_is_ready_for_replacement(visible) && visible & required == required
        }
        None => false,
    }
}

fn content_bit(hwnd: HWND) -> u32 {
    let class = class_name(hwnd);
    if class.eq_ignore_ascii_case("Start") {
        START_CONTENT
    } else if class.eq_ignore_ascii_case("MSTaskListWClass") {
        TASK_LIST_CONTENT
    } else if class.eq_ignore_ascii_case("MSTaskSwWClass") {
        TASK_BAND_CONTENT
    } else {
        0
    }
}

/// XAML Start buttons have no classic Start HWND. Query UI Automation only
/// when the tray has a visible XAML host and task band. A timed-out provider
/// can delay the caller by at most 900 ms and cannot create unbounded workers.
fn xaml_start_present(lease: &TaskbarLease) -> bool {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc;
    use std::time::Duration;

    static QUERY_RUNNING: AtomicBool = AtomicBool::new(false);
    struct QueryGuard;
    impl Drop for QueryGuard {
        fn drop(&mut self) {
            QUERY_RUNNING.store(false, Ordering::Release);
        }
    }
    if QUERY_RUNNING.swap(true, Ordering::AcqRel) {
        return false;
    }
    let lease = *lease;
    let (sender, receiver) = mpsc::sync_channel(1);
    if std::thread::Builder::new()
        .name("taskbar-start-query".into())
        .spawn(move || {
            let _guard = QueryGuard;
            sender.send(query_xaml_start(lease)).is_ok()
        })
        .is_err()
    {
        QUERY_RUNNING.store(false, Ordering::Release);
        return false;
    }
    receiver
        .recv_timeout(Duration::from_millis(900))
        .unwrap_or(false)
        && lease.is_valid_primary()
}

fn query_xaml_start(lease: TaskbarLease) -> bool {
    use std::mem::ManuallyDrop;
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
        CoUninitialize,
    };
    use windows::Win32::System::Variant::{
        VARIANT, VARIANT_0, VARIANT_0_0, VARIANT_0_0_0, VT_BSTR, VariantClear,
    };
    use windows::Win32::UI::Accessibility::{
        CUIAutomation8, IUIAutomation, IUIAutomation2, TreeScope_Descendants,
        UIA_AutomationIdPropertyId, UIA_ButtonControlTypeId,
    };
    use windows::core::{BSTR, Interface};
    use windows_sys::Win32::UI::HiDpi::{
        DPI_AWARENESS_CONTEXT, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        SetThreadDpiAwarenessContext,
    };

    struct DpiContext(DPI_AWARENESS_CONTEXT);
    impl Drop for DpiContext {
        fn drop(&mut self) {
            // SAFETY: restore the context returned by SetThreadDpiAwarenessContext.
            unsafe { SetThreadDpiAwarenessContext(self.0) };
        }
    }
    let previous =
        // SAFETY: the worker restores the previous DPI context before returning.
        unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    if previous.is_null() {
        return false;
    }
    let _dpi = DpiContext(previous);

    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            // SAFETY: this guard is created only after successful initialization.
            unsafe { CoUninitialize() };
        }
    }
    // SAFETY: this worker owns its COM apartment and all interfaces below.
    if unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_err() {
        return false;
    }
    let _apartment = Apartment;
    // SAFETY: COM is initialized on this thread.
    let Ok(automation): windows::core::Result<IUIAutomation> =
        (unsafe { CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER) })
    else {
        return false;
    };
    let Ok(bounded) = automation.cast::<IUIAutomation2>() else {
        return false;
    };
    // SAFETY: configure bounded provider calls before querying the desktop.
    let timeouts_configured = unsafe {
        bounded.SetConnectionTimeout(500).is_ok() && bounded.SetTransactionTimeout(500).is_ok()
    };
    if !timeouts_configured {
        return false;
    }
    let mut value = VARIANT {
        Anonymous: VARIANT_0 {
            Anonymous: ManuallyDrop::new(VARIANT_0_0 {
                vt: VT_BSTR,
                Anonymous: VARIANT_0_0_0 {
                    bstrVal: ManuallyDrop::new(BSTR::from("StartButton")),
                },
                ..Default::default()
            }),
        },
    };
    // SAFETY: value owns a BSTR until VariantClear, including on failure.
    let condition =
        unsafe { automation.CreatePropertyCondition(UIA_AutomationIdPropertyId, &value) };
    // SAFETY: value was initialized above and has not been cleared.
    let cleared = unsafe { VariantClear(&raw mut value) }.is_ok();
    let Ok(condition) = condition else {
        return false;
    };
    if !cleared || !lease.is_valid_primary() {
        return false;
    }
    let mut tray = RECT::default();
    // SAFETY: the lease is revalidated before reading the tray rectangle.
    if unsafe { GetWindowRect(lease.hwnd as HWND, &raw mut tray) } == 0 {
        return false;
    }
    // SAFETY: all UIA interfaces remain in this apartment.
    let Ok(root) = (unsafe {
        automation.ElementFromHandle(windows::Win32::Foundation::HWND(lease.hwnd as *mut _))
    }) else {
        return false;
    };
    // SAFETY: root and condition belong to the current COM apartment.
    let Ok(elements) = (unsafe { root.FindAll(TreeScope_Descendants, &condition) }) else {
        return false;
    };
    // SAFETY: elements is the valid array returned by FindAll.
    let Ok(length) = (unsafe { elements.Length() }) else {
        return false;
    };
    (0..length.min(16)).any(|index| {
        // SAFETY: property reads are on an element returned by UIA.
        unsafe {
            let Ok(element) = elements.GetElement(index) else {
                return false;
            };
            if element.CurrentProcessId().ok() != Some(lease.pid as i32)
                || element.CurrentControlType().ok() != Some(UIA_ButtonControlTypeId)
                || !element
                    .CurrentIsOffscreen()
                    .is_ok_and(|value| !value.as_bool())
            {
                return false;
            }
            element.CurrentBoundingRectangle().is_ok_and(|rect| {
                rect.right > rect.left
                    && rect.bottom > rect.top
                    && rect.right > tray.left
                    && rect.left < tray.right
                    && rect.bottom > tray.top
                    && rect.top < tray.bottom
            })
        }
    })
}

/// Returns the visible content classes under the current primary tray, and
/// optionally reveals only classes recorded before replacement.
pub fn primary_content(lease: &TaskbarLease, reveal: u32) -> Option<u32> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumChildWindows, IsChild, SW_SHOWNOACTIVATE, ShowWindow,
    };

    struct Content {
        primary: usize,
        pid: u32,
        reveal: u32,
        visible: u32,
        xaml_host: bool,
    }
    unsafe extern "system" fn visit(hwnd: HWND, param: LPARAM) -> i32 {
        // SAFETY: EnumChildWindows is synchronous and the caller owns Content.
        let content = unsafe { &mut *(param as *mut Content) };
        // SAFETY: IsChild rejects handles recycled outside the primary tray.
        if unsafe { IsChild(content.primary as HWND, hwnd) } == 0 || process_id(hwnd) != content.pid
        {
            return 1;
        }
        let bit = content_bit(hwnd);
        // SAFETY: hwnd is a child from the current synchronous enumeration.
        let visible = unsafe { IsWindowVisible(hwnd) } != 0;
        if class_name(hwnd) == "Windows.UI.Composition.DesktopWindowContentBridge" {
            // Reveal only a host recorded as present before takeover.
            // SAFETY: hwnd is a validated child of the current Explorer tray.
            unsafe {
                if content.reveal & XAML_START_CONTENT != 0 && !visible {
                    ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                }
                content.xaml_host |= IsWindowVisible(hwnd) != 0;
            }
        }
        if bit != 0 {
            // SAFETY: the child belongs to the validated shell process.
            unsafe {
                if content.reveal & bit != 0 && IsWindowVisible(hwnd) == 0 {
                    ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                }
                if IsWindowVisible(hwnd) != 0 {
                    content.visible |= bit;
                }
            }
        }
        1
    }
    if !lease.is_valid_primary() {
        return None;
    }
    let mut content = Content {
        primary: lease.hwnd,
        pid: lease.pid,
        reveal,
        visible: 0,
        xaml_host: false,
    };
    // SAFETY: the stack value remains live until the synchronous enumeration ends.
    unsafe {
        EnumChildWindows(
            lease.hwnd as HWND,
            Some(visit),
            (&raw mut content) as LPARAM,
        );
    }
    if content.xaml_host
        && content.visible & START_CONTENT == 0
        && content.visible & (TASK_LIST_CONTENT | TASK_BAND_CONTENT) != 0
        && xaml_start_present(lease)
    {
        content.visible |= XAML_START_CONTENT;
    }
    lease.is_valid_primary().then_some(content.visible)
}

/// Explorer's primary taskbar, skipping any `Shell_TrayWnd` the shell does not own.
pub fn find() -> Option<TaskbarLease> {
    let class = wide(TRAY_WINDOW_CLASS);
    let mut candidate: HWND = std::ptr::null_mut();
    // SAFETY: top-level window iteration with null-terminated class name.
    unsafe {
        loop {
            candidate = FindWindowExW(
                std::ptr::null_mut(),
                candidate,
                class.as_ptr(),
                std::ptr::null(),
            );
            if candidate.is_null() {
                return None;
            }
            if let Some(lease) = TaskbarLease::capture(candidate) {
                return Some(lease);
            }
        }
    }
}

/// Acquires a re-validated lease. False means Explorer's taskbar is absent or
/// was replaced mid-scan (cold boot / shell restart).
pub fn try_acquire() -> Option<TaskbarLease> {
    find().filter(TaskbarLease::is_valid)
}

/// Finds the Explorer tray on the owner's display without confusing the main
/// dock with the Windows primary display. Tray handles are revalidated on use.
pub fn for_window(owner: usize) -> Option<TaskbarLease> {
    if owner == 0 {
        return None;
    }
    // SAFETY: MonitorFromWindow tolerates a destroyed HWND and returns null.
    let monitor = unsafe { MonitorFromWindow(owner as HWND, MONITOR_DEFAULTTONULL) };
    if monitor.is_null() {
        return None;
    }
    let matches = |lease: &TaskbarLease| {
        lease.is_valid()
            // SAFETY: the lease is validated and the query does not mutate it.
            && unsafe { MonitorFromWindow(lease.hwnd as HWND, MONITOR_DEFAULTTONULL) == monitor }
    };
    try_acquire()
        .filter(matches)
        .or_else(|| find_secondary_leases().into_iter().find(matches))
}

/// Re-validated secondary taskbars; primary tray visibility alone is not enough
/// to confirm that Explorer's full taskbar is back after a restart.
pub fn find_secondary_leases() -> Vec<TaskbarLease> {
    unsafe extern "system" fn visit(hwnd: HWND, lparam: LPARAM) -> i32 {
        // SAFETY: `lparam` points at a Vec alive for the synchronous enumeration.
        unsafe {
            let output = &mut *(lparam as *mut Vec<TaskbarLease>);
            if class_name(hwnd).eq_ignore_ascii_case(SECONDARY_TRAY_WINDOW_CLASS)
                && let Some(lease) = TaskbarLease::capture(hwnd)
            {
                output.push(lease);
            }
            1
        }
    }

    let mut leases = Vec::new();
    // SAFETY: synchronous Win32 enumeration; the Vec outlives the callback.
    unsafe {
        EnumWindows(Some(visit), std::ptr::from_mut(&mut leases) as LPARAM);
    }
    leases
}

#[cfg(test)]
#[path = "../tests/unit/native_tray_tests.rs"]
mod tests;
