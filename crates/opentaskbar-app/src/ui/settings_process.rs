//! Zero-GPUI Settings process launcher, single-instance focus helper, and IPC contract.
//!
//! The dock (`OpenTaskBar.exe`) re-invokes itself with `--settings` on demand; the product
//! binary dispatches that request to the GPUI Settings UI in the child process, so the dock
//! runtime never links against `gpui` and closing Settings frees 100% of GPUI memory.

use std::ffi::OsStr;
use std::process::{Child, Command};
use std::sync::Mutex;

use windows_sys::Win32::Foundation::{HWND, LPARAM};
use windows_sys::Win32::System::Threading::GetCurrentProcessId;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, EnumWindows, GetPropW, GetWindowThreadProcessId, HWND_BROADCAST, IsIconic,
    IsWindowVisible, PostMessageW, RegisterWindowMessageW, SW_RESTORE, SendNotifyMessageW,
    SetForegroundWindow, ShowWindow, WM_CLOSE,
};

use crate::platform::win32_helpers::wide;

/// Legacy companion Settings executable name, still used by the updater's
/// dual-binary ZIP updates and the platform sibling-resolution contract.
pub const SETTINGS_EXE_NAME: &str = "OpenTaskBarSettings.exe";
/// CLI flag preserved for direct Settings invocation and `OpenTaskBar.exe --settings` dispatch.
pub const SETTINGS_ARG: &str = "--settings";
/// Deep-link CLI flag opening Settings directly on a widget card.
pub const SETTINGS_WIDGET_ARG: &str = "--settings-widget";
/// Broadcast Win32 window message sent by Settings to live dock/island windows on save.
pub const RELOAD_MSG_NAME: &str = "OpenTaskBarReloadSettings";
/// Window property marking the live Settings HWND across processes.
pub const SETTINGS_WINDOW_PROP: &str = "OpenTaskbarSettingsWindow";
/// Per-session named mutex owned by the running Settings process.
pub const SETTINGS_MUTEX_NAME: &str = r"Local\OpenTaskbar.SettingsWindow";

/// Live Settings child processes spawned by the dock so dock shutdown can close them cleanly.
pub static SETTINGS_CHILDREN: Mutex<Vec<Child>> = Mutex::new(Vec::new());

/// Returns `true` when `args` request the Settings UI (e.g. `OpenTaskBar.exe --settings ...`).
#[must_use]
pub fn is_settings_cli_request(args: &[String]) -> bool {
    args.iter().any(|arg| {
        arg == SETTINGS_ARG || arg == SETTINGS_WIDGET_ARG || arg.starts_with("--settings-widget=")
    })
}

// Sibling-executable resolution lives in the platform crate so startup
// registration, toast activation, and the updater share one implementation;
// re-exported here to keep the settings-process launch contract in one module.
pub use opentaskbar_platform::settings_exe::{is_settings_executable, resolve_dock_executable};

/// Finds a live Settings window owned by another process.
#[must_use]
pub fn find_settings_window() -> Option<HWND> {
    struct Search {
        prop: Vec<u16>,
        own_pid: u32,
        found: HWND,
    }
    unsafe extern "system" fn visit(hwnd: HWND, lparam: LPARAM) -> i32 {
        // SAFETY: `lparam` points at the live `Search` for the duration of `EnumWindows`.
        unsafe {
            let search = &mut *(lparam as *mut Search);
            if GetPropW(hwnd, search.prop.as_ptr()).is_null() {
                return 1;
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, &mut pid);
            if pid == search.own_pid {
                return 1;
            }
            search.found = hwnd;
        }
        0
    }
    let mut search = Search {
        prop: wide(SETTINGS_WINDOW_PROP),
        // SAFETY: querying the current process identifier has no preconditions.
        own_pid: unsafe { GetCurrentProcessId() },
        found: std::ptr::null_mut(),
    };
    // SAFETY: the callback only touches `search`, which outlives the enumeration.
    unsafe {
        EnumWindows(Some(visit), (&raw mut search) as LPARAM);
    }
    (!search.found.is_null()).then_some(search.found)
}

/// Restores (if minimized) and focuses an existing Settings window.
///
/// Returns `true` when an existing Settings window was found and activated.
pub fn focus_existing_settings_window() -> bool {
    let Some(hwnd) = find_settings_window() else {
        return false;
    };
    // SAFETY: plain show/focus calls on a window discovered during enumeration;
    // a window that closed in between makes these calls fail harmlessly.
    unsafe {
        if IsIconic(hwnd) != 0 || IsWindowVisible(hwnd) == 0 {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let _ = BringWindowToTop(hwnd);
        let _ = SetForegroundWindow(hwnd);
    }
    true
}

fn track_settings_child(child: Child) {
    if let Ok(mut children) = SETTINGS_CHILDREN.lock() {
        // Drop exited children: a reused PID must never receive our WM_CLOSE.
        children.retain_mut(|existing| matches!(existing.try_wait(), Ok(None)));
        children.push(child);
    }
}

/// Spawns a `--settings` re-invocation of this executable with `args` and tracks the
/// child for clean dock shutdown. The product binary dispatches the request to the
/// GPUI Settings UI in the child process, which frees all GPUI memory on close.
pub fn spawn_settings_with_args<I, S>(args: I) -> bool
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let Ok(exe) = std::env::current_exe() else {
        opentaskbar_core::log::error("Cannot open Settings: current_exe failed.");
        return false;
    };
    match Command::new(&exe).args(args).spawn() {
        Ok(child) => {
            track_settings_child(child);
            true
        }
        Err(error) => {
            opentaskbar_core::log::error(format!(
                "Cannot open Settings ({}): {error}",
                exe.display()
            ));
            false
        }
    }
}

/// Opens (or focuses an already open) Settings window from the dock.
pub fn spawn_settings_window() {
    // Single-instance Settings: focus the live window instead of starting a second process.
    // (The Settings process also holds a named mutex, so a racing launch still dedups.)
    if focus_existing_settings_window() {
        return;
    }
    let _ = spawn_settings_with_args([SETTINGS_ARG]);
}

/// Posts `WM_CLOSE` to Settings windows spawned by this dock. Called after the dock message
/// loop ends so quitting from the taskbar never leaves a stray Settings window behind.
pub fn close_spawned_settings_windows() {
    let Ok(mut children) = SETTINGS_CHILDREN.lock() else {
        return;
    };
    // Keep the Child handles alive through the enumeration: holding them prevents PID reuse.
    children.retain_mut(|child| matches!(child.try_wait(), Ok(None)));
    let pids: Vec<u32> = children.iter().map(Child::id).collect();
    if pids.is_empty() {
        return;
    }

    struct CloseContext {
        pids: Vec<u32>,
        closed: Vec<bool>,
    }
    unsafe extern "system" fn close_settings_window(hwnd: HWND, lparam: LPARAM) -> i32 {
        // SAFETY: `lparam` points at a live `CloseContext` for the duration of `EnumWindows`.
        unsafe {
            let context = &mut *(lparam as *mut CloseContext);
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, &mut pid);
            if let Some(index) = context.pids.iter().position(|candidate| *candidate == pid)
                && IsWindowVisible(hwnd) != 0
                && PostMessageW(hwnd, WM_CLOSE, 0, 0) != 0
            {
                context.closed[index] = true;
            }
        }
        1
    }

    let closed = vec![false; pids.len()];
    let mut context = CloseContext { pids, closed };
    // SAFETY: the callback only touches `context`, which outlives the enumeration.
    unsafe {
        let _ = EnumWindows(Some(close_settings_window), (&raw mut context) as LPARAM);
    }
    // A Settings process with no window yet (opened just before Exit) would otherwise survive
    // and show a window after the dock is gone. No window means nothing to save gracefully.
    for (child, closed) in children.iter_mut().zip(context.closed) {
        if !closed {
            let _ = child.kill();
        }
    }
}

/// Broadcasts the settings-reload window message so running dock/island windows refresh live.
pub fn notify_docks_reload() {
    let msg_name = wide(RELOAD_MSG_NAME);
    // SAFETY: NUL-terminated UTF-16 message name; `SendNotifyMessageW` is non-blocking.
    unsafe {
        let msg = RegisterWindowMessageW(msg_name.as_ptr());
        if msg != 0 {
            let _ = SendNotifyMessageW(HWND_BROADCAST, msg, 0, 0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_settings_cli_flags() {
        assert!(is_settings_cli_request(&["--settings".to_owned()]));
        assert!(is_settings_cli_request(&[
            "--settings-widget".to_owned(),
            "weather".to_owned()
        ]));
        assert!(is_settings_cli_request(&[
            "--settings-widget=clock".to_owned()
        ]));
        assert!(!is_settings_cli_request(&[]));
        assert!(!is_settings_cli_request(&["--restore".to_owned()]));
        assert!(!is_settings_cli_request(&["--extract-icons".to_owned()]));
    }

    #[test]
    fn closing_spawned_settings_windows_with_no_children_is_safe() {
        close_spawned_settings_windows();
        close_spawned_settings_windows();
        assert!(
            SETTINGS_CHILDREN
                .lock()
                .is_ok_and(|children| children.is_empty())
        );
    }
}
