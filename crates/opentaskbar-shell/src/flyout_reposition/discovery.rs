//! Process/window discovery, the PID image-path cache and Win32 window helpers.
#![allow(clippy::borrow_as_ptr)] // windows-rs out-params intentionally take `&mut`/`&` receivers
#![allow(clippy::undocumented_unsafe_blocks)] // legacy Win32 wrappers; new unsafe blocks must carry SAFETY comments

use std::collections::{HashMap, HashSet};
use std::mem::size_of;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use opentaskbar_core::wide;
use windows_sys::Win32::Foundation::{CloseHandle, HWND, LPARAM, RECT, TRUE};
use windows_sys::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFOEXW, MonitorFromRect,
};
use windows_sys::Win32::System::ProcessStatus::EnumProcesses;
use windows_sys::Win32::System::Threading::{
    OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, FindWindowW, GetClassNameW, GetSystemMetrics, GetWindowRect, GetWindowTextW,
    GetWindowThreadProcessId, IsWindow, IsWindowVisible, SM_CXSCREEN, SM_CYSCREEN, SetWindowPos,
};

use super::model::{
    Anchor, CONTROL_CENTER_CLASS, CORE_WINDOW_CLASS, PID_EXE_CACHE, PID_EXE_CACHE_TTL,
    SEARCH_TITLES, SHELL_EXPERIENCE_EXE, START_MENU_EXE, START_TITLES, SWP_FLAGS,
};
use crate::flyout_writer;

fn process_exe(pid: u32) -> Option<String> {
    if pid == 0 {
        return None;
    }
    // SAFETY: a limited-query handle is opened and closed within this block.
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return None;
        }
        let mut buffer = [0u16; 1024];
        let mut len = buffer.len() as u32;
        let ok = QueryFullProcessImageNameW(handle, 0, buffer.as_mut_ptr(), &mut len);
        CloseHandle(handle);
        (ok == TRUE && len > 0).then(|| String::from_utf16_lossy(&buffer[..len as usize]))
    }
}

pub(crate) fn pid_exe_cache() -> &'static Mutex<HashMap<u32, (String, Instant)>> {
    PID_EXE_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Pure TTL check. `Instant::duration_since` saturates at zero, so a timestamp
/// from the future is treated as fresh rather than panicking.
#[must_use]
pub(crate) fn cache_entry_fresh(sampled_at: Instant, now: Instant, ttl: Duration) -> bool {
    now.duration_since(sampled_at) < ttl
}

#[must_use]
fn non_empty_exe(exe: &str) -> Option<String> {
    (!exe.is_empty()).then(|| exe.to_owned())
}

/// Returns the cached image path for `pid`, querying `lookup` only when no fresh
/// entry exists. `now` is injected so the TTL can be verified without sleeping
/// or depending on the wall clock; production always passes `Instant::now()`.
/// A poisoned mutex is treated as a cache miss (and simply bypasses caching),
/// preserving the old fail-closed behavior instead of propagating a panic.
pub(crate) fn cached_process_exe_with(
    pid: u32,
    now: Instant,
    lookup: impl FnOnce(u32) -> Option<String>,
) -> Option<String> {
    if pid == 0 {
        return None;
    }
    let cache = pid_exe_cache();
    if let Ok(guard) = cache.lock()
        && let Some((exe, sampled_at)) = guard.get(&pid)
        && cache_entry_fresh(*sampled_at, now, PID_EXE_CACHE_TTL)
    {
        return non_empty_exe(exe);
    }
    // Failures are cached as an empty string too: a dead PID stays invalid for
    // this short window instead of reopening the process on every 200 ms tick.
    let exe = lookup(pid).unwrap_or_default();
    if let Ok(mut guard) = cache.lock() {
        guard.retain(|_, (_, at)| cache_entry_fresh(*at, now, PID_EXE_CACHE_TTL));
        guard.insert(pid, (exe.clone(), now));
    }
    non_empty_exe(&exe)
}

fn process_exe_cached(pid: u32) -> Option<String> {
    cached_process_exe_with(pid, Instant::now(), process_exe)
}

fn is_cloaked(hwnd: HWND) -> bool {
    let mut cloaked = 0u32;
    // SAFETY: reading a single DWORD attribute from a live window handle.
    let hr = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED as u32,
            std::ptr::from_mut(&mut cloaked).cast(),
            size_of::<u32>() as u32,
        )
    };
    hr == 0 && cloaked != 0
}

pub(crate) fn is_window_live(hwnd: usize) -> bool {
    if hwnd == 0 {
        return false;
    }
    let handle = hwnd as HWND;
    // SAFETY: liveness/visibility queries and a DWM attribute read; all Win32
    // calls tolerate stale handles and return an error status instead.
    unsafe { IsWindow(handle) == TRUE && IsWindowVisible(handle) == TRUE && !is_cloaked(handle) }
}

/// Exact executable-name match (not a partial `ends_with`), case-insensitive.
/// Both the Windows 10/11 Start host and the Windows 11 ShellExperienceHost are
/// accepted; a lookalike such as `evil-startmenuexperiencehost.exe` is not.
#[must_use]
pub fn exe_is_start_host(exe: &str) -> bool {
    let name = exe.rsplit(['\\', '/']).next().unwrap_or(exe);
    let name = name.trim().to_ascii_lowercase();
    name == START_MENU_EXE || name == SHELL_EXPERIENCE_EXE
}

fn pid_is_start_host(pid: u32) -> bool {
    process_exe_cached(pid).is_some_and(|exe| exe_is_start_host(&exe))
}
#[must_use]
pub fn is_start_title(title: &str) -> bool {
    let needle = title.trim().to_lowercase();
    START_TITLES
        .iter()
        .any(|known| known.to_lowercase() == needle)
}

/// Validates a hint before moving it: non-null, live, visible, uncloaked and
/// owned by a Start host process. The PID check is mandatory on *every* branch,
/// including the localized CoreWindow title fallback (a cloak-event HWND may
/// be recycled by an unrelated process).
#[must_use]
pub fn is_valid_hwnd(hwnd: usize) -> bool {
    if !is_window_live(hwnd) {
        return false;
    }
    let handle = hwnd as HWND;
    // SAFETY: reading the PID and class of a window that just passed liveness.
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(handle, &mut pid);
        if pid == 0 || !pid_is_start_host(pid) {
            return false;
        }
        let mut class = [0u16; 64];
        let len = GetClassNameW(handle, class.as_mut_ptr(), class.len() as i32);
        if len <= 0 {
            return false;
        }
        let class = String::from_utf16_lossy(&class[..len as usize]);
        if class.trim().to_lowercase() != CORE_WINDOW_CLASS {
            // A non-CoreWindow top-level window of the Start host (the Win11
            // XAML canvas) is still a valid move target.
            return true;
        }
        let mut title = [0u16; 128];
        let len = GetWindowTextW(handle, title.as_mut_ptr(), title.len() as i32);
        let title = String::from_utf16_lossy(&title[..len.max(0) as usize]);
        is_start_title(&title)
    }
}
pub(crate) fn window_rect(hwnd: usize) -> Option<RECT> {
    if hwnd == 0 {
        return None;
    }
    let mut rect: RECT = unsafe { std::mem::zeroed() };
    // SAFETY: reading the rect of a live window handle; a stale handle fails.
    let ok = unsafe { GetWindowRect(hwnd as HWND, &mut rect) == TRUE };
    ok.then_some(rect)
}
pub(crate) fn rect_area(rect: RECT) -> i64 {
    i64::from(rect.right - rect.left) * i64::from(rect.bottom - rect.top)
}
fn start_menu_pids() -> HashSet<u32> {
    let mut ids = vec![0u32; 1024];
    loop {
        let mut needed = 0u32;
        let capacity = ids.len();
        let bytes = capacity * size_of::<u32>();
        // SAFETY: `ids` is a properly sized u32 buffer for the whole loop.
        let ok = unsafe { EnumProcesses(ids.as_mut_ptr(), bytes as u32, &mut needed) };
        if ok != TRUE {
            return HashSet::new();
        }
        let count = (needed as usize / size_of::<u32>()).min(capacity);
        ids.truncate(count);
        if needed as usize <= bytes || capacity >= 16_384 {
            break;
        }
        ids.resize((capacity * 2).min(16_384), 0);
    }
    ids.into_iter()
        .filter(|&pid| pid_is_start_host(pid))
        .collect()
}
struct Discovery<'a> {
    pids: &'a HashSet<u32>,
    hwnd: usize,
    area: i64,
    is_core: bool,
}

/// Finds the real Start window. A cloaked window or a zero-size rect is never
/// accepted, but a tiny rect *is*: during the Windows 10 entrance animation
/// that small popup is the only real flyout we can move.
#[must_use]
pub fn find_start_window() -> Option<usize> {
    let pids = start_menu_pids();
    let mut discovery = Discovery {
        pids: &pids,
        hwnd: 0,
        area: 0,
        is_core: false,
    };
    // SAFETY: synchronous enumeration; the context outlives every callback.
    unsafe {
        EnumWindows(
            Some(visit_window),
            std::ptr::from_mut(&mut discovery) as LPARAM,
        );
    }
    if discovery.hwnd != 0 {
        return Some(discovery.hwnd);
    }
    find_start_window_by_title()
}

unsafe extern "system" fn visit_window(hwnd: HWND, lparam: LPARAM) -> i32 {
    // SAFETY: `lparam` carries a mutable reference alive for the enumeration.
    unsafe {
        let discovery = &mut *(lparam as *mut Discovery<'_>);
        if IsWindow(hwnd) != TRUE || IsWindowVisible(hwnd) != TRUE || is_cloaked(hwnd) {
            return 1;
        }
        let Some(rect) = window_rect(hwnd as usize) else {
            return 1;
        };
        let area = rect_area(rect);
        if area <= 0 {
            return 1;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if !discovery.pids.contains(&pid) {
            return 1;
        }
        let mut class = [0u16; 64];
        let len = GetClassNameW(hwnd, class.as_mut_ptr(), class.len() as i32);
        let is_core = len > 0
            && String::from_utf16_lossy(&class[..len as usize])
                .eq_ignore_ascii_case(CORE_WINDOW_CLASS);
        if area > discovery.area || (area == discovery.area && is_core && !discovery.is_core) {
            discovery.hwnd = hwnd as usize;
            discovery.area = area;
            discovery.is_core = is_core;
        }
        1
    }
}

fn find_start_window_by_title() -> Option<usize> {
    let class = wide(CORE_WINDOW_CLASS);
    for title in START_TITLES {
        let name = wide(title);
        // SAFETY: null-terminated UTF-16 literals; the handle is validated next.
        let hwnd = unsafe { FindWindowW(class.as_ptr(), name.as_ptr()) };
        if hwnd.is_null() {
            continue;
        }
        // PID is mandatory here too: the title/class pair alone must never
        // authorize moving a recycled handle owned by another process.
        if is_valid_hwnd(hwnd as usize)
            && window_rect(hwnd as usize).is_some_and(|r| rect_area(r) > 0)
        {
            return Some(hwnd as usize);
        }
    }
    None
}
/// True when `hwnd` belongs to one of the exact host executable names. Unlike
/// a class/title match this cannot authorize moving a recycled handle owned by
/// an unrelated process.
fn window_belongs_to(hwnd: usize, exe_names: &[&str]) -> bool {
    let mut pid = 0u32;
    // SAFETY: querying the PID of a handle discovered in this enumeration pass.
    unsafe { GetWindowThreadProcessId(hwnd as HWND, &mut pid) };
    if pid == 0 {
        return false;
    }
    process_exe(pid).is_some_and(|exe| {
        let name = flyout_writer::exe_file_name(&exe)
            .trim()
            .to_ascii_lowercase();
        exe_names.iter().any(|candidate| name == *candidate)
    })
}

/// Windows 10 Search fallback (`FindLegacySearchWindows`): a localized
/// `Windows.UI.Core.CoreWindow` whose PID still belongs to a Search host.
fn find_search_window_by_title() -> Option<usize> {
    let class = wide(CORE_WINDOW_CLASS);
    for title in SEARCH_TITLES {
        let name = wide(title);
        // SAFETY: null-terminated UTF-16 literals; the handle is validated next.
        let hwnd = unsafe { FindWindowW(class.as_ptr(), name.as_ptr()) };
        if hwnd.is_null() || !is_window_live(hwnd as usize) {
            continue;
        }
        if window_belongs_to(hwnd as usize, flyout_writer::SEARCH_EXES)
            && window_rect(hwnd as usize).is_some_and(|r| rect_area(r) > 0)
        {
            return Some(hwnd as usize);
        }
    }
    None
}

/// Finds Search windows with the same PID check the journal writer uses. The
/// caller picks the largest rect (matching `OrderByDescending(area)`).
pub(crate) fn find_search_windows() -> Vec<usize> {
    let mut windows: Vec<usize> = flyout_writer::find_flyout_windows(flyout_writer::SEARCH_EXES)
        .into_iter()
        .map(|(hwnd, _)| hwnd)
        .collect();
    if windows.is_empty()
        && let Some(hwnd) = find_search_window_by_title()
    {
        windows.push(hwnd);
    }
    windows
}

/// Returns the largest currently live Search flyout window, if any.
#[must_use]
pub fn find_search_window() -> Option<usize> {
    largest_window(find_search_windows())
}

/// Control Center is a specific window class; the PID check keeps a spoofed
/// class name from authorizing a move of an unrelated application.
pub(crate) fn find_control_center_window() -> Option<usize> {
    let class = wide(CONTROL_CENTER_CLASS);
    // SAFETY: a fixed null-terminated class name with a null window title.
    let hwnd = unsafe { FindWindowW(class.as_ptr(), std::ptr::null()) };
    if hwnd.is_null() || !is_window_live(hwnd as usize) {
        return None;
    }
    if !window_belongs_to(hwnd as usize, flyout_writer::CONTROL_CENTER_EXES) {
        return None;
    }
    window_rect(hwnd as usize)
        .is_some_and(|r| rect_area(r) > 0)
        .then_some(hwnd as usize)
}
pub(crate) fn work_area(anchor: Anchor) -> Anchor {
    let rect = RECT {
        left: anchor.left,
        top: anchor.top,
        right: anchor.right,
        bottom: anchor.bottom,
    };
    // SAFETY: `rect` is a valid input, `info` is sized correctly for the call.
    unsafe {
        let monitor = MonitorFromRect(&rect, MONITOR_DEFAULTTONEAREST);
        let mut info: MONITORINFOEXW = std::mem::zeroed();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        if !monitor.is_null()
            && GetMonitorInfoW(monitor, std::ptr::from_mut(&mut info).cast()) == TRUE
        {
            let work = info.monitorInfo.rcWork;
            return Anchor {
                left: work.left,
                top: work.top,
                right: work.right,
                bottom: work.bottom,
            };
        }
        let width = GetSystemMetrics(SM_CXSCREEN);
        let height = GetSystemMetrics(SM_CYSCREEN);
        Anchor {
            left: 0,
            top: 0,
            right: width,
            bottom: height,
        }
    }
}

pub(crate) fn apply_position(hwnd: usize, x: i32, y: i32) -> bool {
    if hwnd == 0 {
        return false;
    }
    // SAFETY: position-only update with no resize, Z-order or focus change.
    unsafe { SetWindowPos(hwnd as HWND, std::ptr::null_mut(), x, y, 0, 0, SWP_FLAGS) == TRUE }
}
/// Picks the largest live window (the reference `OrderByDescending(area).First()`).
pub(crate) fn largest_window(candidates: Vec<usize>) -> Option<usize> {
    let mut best: Option<(usize, i64)> = None;
    for hwnd in candidates {
        if !is_window_live(hwnd) {
            continue;
        }
        let Some(rect) = window_rect(hwnd) else {
            continue;
        };
        let area = rect_area(rect);
        if area > 0 && best.is_none_or(|(_, previous)| area > previous) {
            best = Some((hwnd, area));
        }
    }
    best.map(|(hwnd, _)| hwnd)
}
pub(crate) fn window_pid(hwnd: usize) -> u32 {
    let mut pid = 0u32;
    // SAFETY: querying the PID of a handle validated by the caller.
    unsafe { GetWindowThreadProcessId(hwnd as HWND, &mut pid) };
    pid
}
