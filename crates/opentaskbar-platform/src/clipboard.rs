//! Passive, event-driven Win32 clipboard access for the opt-in Clipboard History widget.
//!
//! Nothing here polls. [`ClipboardListener`] owns a message-only window registered with
//! `AddClipboardFormatListener`, so Windows wakes the dock thread only when the clipboard
//! really changes. Reads are conservative and cooperative with other clipboard tools
//! (Ditto, RDP, Windows `Win+V`): content flagged by password managers is never opened, a
//! clipboard that is momentarily held by another process is skipped instead of waited on,
//! and every `OpenClipboard` / `GlobalLock` is paired by an RAII guard on every exit path.
//!
//! The module never persists anything; callers decide what to keep in memory.

use std::cell::Cell;
use std::ffi::c_void;
use std::sync::OnceLock;
use std::time::Duration;

use windows_sys::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_READ, REG_DWORD, RegCloseKey, RegOpenKeyExW, RegQueryValueExW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, HWND_MESSAGE, RegisterClassExW,
    WM_CLIPBOARDUPDATE, WNDCLASSEXW,
};

/// `CF_UNICODETEXT`: declared locally so the OLE bindings stay out of the build.
const CF_UNICODETEXT: u32 = 13;
/// `GMEM_MOVEABLE`: the allocation class `SetClipboardData` requires.
const GMEM_MOVEABLE: u32 = 0x0002;
/// Registered clipboard format that password managers set to opt out of monitoring.
const EXCLUDE_FORMAT: &str = "ExcludeClipboardContentFromMonitorProcessing";
/// Registered clipboard format that KeePass and other password managers set to opt out.
const VIEWER_IGNORE_FORMAT: &str = "Clipboard Viewer Ignore";
/// Registered clipboard format carrying a DWORD: `0` forbids Windows clipboard history.
const CAN_INCLUDE_FORMAT: &str = "CanIncludeInHistory";
/// Upper bound on UTF-16 units copied out of a clipboard block (the store keeps far less).
const MAX_READ_UNITS: usize = 8192;
/// Attempts and spacing for the user-initiated write-back when another tool holds the board.
const WRITE_ATTEMPTS: u32 = 3;
const WRITE_RETRY_DELAY: Duration = Duration::from_millis(5);
const SINK_CLASS_NAME: &str = "OpenTaskBarClipboardSink";

#[link(name = "user32")]
unsafe extern "system" {
    fn AddClipboardFormatListener(hwnd: HWND) -> i32;
    fn RemoveClipboardFormatListener(hwnd: HWND) -> i32;
    fn OpenClipboard(hwnd: HWND) -> i32;
    fn CloseClipboard() -> i32;
    fn EmptyClipboard() -> i32;
    fn GetClipboardData(format: u32) -> HANDLE;
    fn SetClipboardData(format: u32, mem: HANDLE) -> HANDLE;
    fn IsClipboardFormatAvailable(format: u32) -> i32;
    fn RegisterClipboardFormatW(name: *const u16) -> u32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GlobalAlloc(flags: u32, bytes: usize) -> HANDLE;
    fn GlobalFree(mem: HANDLE) -> HANDLE;
    fn GlobalLock(mem: HANDLE) -> *mut c_void;
    fn GlobalUnlock(mem: HANDLE) -> i32;
    fn GlobalSize(mem: HANDLE) -> usize;
}

/// Why a clipboard change was deliberately not read into the history.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkipReason {
    /// The source app set `ExcludeClipboardContentFromMonitorProcessing` (password managers).
    Excluded,
    /// The source app set `CanIncludeInHistory` to `0`.
    NotInHistory,
}

/// Result of reading the current clipboard text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReadOutcome {
    /// Bounded Unicode text; the store applies its own byte cap and classification.
    Text(String),
    /// Source app asked not to be monitored; the content was never read.
    Skipped(SkipReason),
    /// The clipboard holds no Unicode text (images, files, empty).
    NoText,
    /// Another process holds the clipboard right now; skipped without waiting.
    Busy,
}

/// Why a write-back to the clipboard failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WriteError {
    /// Another process kept the clipboard open for every attempt.
    Busy,
    /// Allocation or Win32 clipboard call failed.
    Failed,
}

/// Pure opt-out policy shared by the read path and its tests.
///
/// `exclude_marker` is whether the exclusion format is present; `can_include` is the DWORD
/// carried by `CanIncludeInHistory` when that format is present.
#[must_use]
pub fn skip_reason(exclude_marker: bool, can_include: Option<u32>) -> Option<SkipReason> {
    if exclude_marker {
        Some(SkipReason::Excluded)
    } else if can_include == Some(0) {
        Some(SkipReason::NotInHistory)
    } else {
        None
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Registered format ID, resolved once. `RegisterClipboardFormatW` only interns a name; it
/// neither opens nor reads the clipboard.
fn registered_format(cell: &'static OnceLock<u32>, name: &str) -> u32 {
    *cell.get_or_init(|| {
        let name = wide(name);
        // SAFETY: `name` is a NUL-terminated UTF-16 string that outlives the call.
        unsafe { RegisterClipboardFormatW(name.as_ptr()) }
    })
}

fn exclude_format() -> u32 {
    static ID: OnceLock<u32> = OnceLock::new();
    registered_format(&ID, EXCLUDE_FORMAT)
}

fn viewer_ignore_format() -> u32 {
    static ID: OnceLock<u32> = OnceLock::new();
    registered_format(&ID, VIEWER_IGNORE_FORMAT)
}

fn can_include_format() -> u32 {
    static ID: OnceLock<u32> = OnceLock::new();
    registered_format(&ID, CAN_INCLUDE_FORMAT)
}

/// Closes the clipboard when dropped, so no exit path can leave it open.
struct OpenGuard;

impl OpenGuard {
    fn open(owner: HWND) -> Option<Self> {
        // SAFETY: `owner` is null or a live window handle; a zero return means another
        // process holds the clipboard and nothing was opened.
        (unsafe { OpenClipboard(owner) } != 0).then_some(Self)
    }
}

impl Drop for OpenGuard {
    fn drop(&mut self) {
        // SAFETY: only constructed after a successful `OpenClipboard` on this thread.
        unsafe {
            CloseClipboard();
        }
    }
}

/// Locks a global block and unlocks it when dropped.
struct LockedBlock {
    handle: HANDLE,
    ptr: *mut c_void,
    size: usize,
}

impl LockedBlock {
    fn lock(handle: HANDLE) -> Option<Self> {
        if handle.is_null() {
            return None;
        }
        // SAFETY: `handle` is a global memory handle returned by the clipboard or
        // `GlobalAlloc`; a null pointer from `GlobalLock` means the lock failed.
        let (ptr, size) = unsafe { (GlobalLock(handle), GlobalSize(handle)) };
        if ptr.is_null() {
            return None;
        }
        Some(Self { handle, ptr, size })
    }
}

impl Drop for LockedBlock {
    fn drop(&mut self) {
        // SAFETY: balances the successful `GlobalLock` in `LockedBlock::lock`.
        unsafe {
            GlobalUnlock(self.handle);
        }
    }
}

/// Reads the `CanIncludeInHistory` DWORD while the clipboard is open.
fn read_can_include() -> Option<u32> {
    if unsafe { IsClipboardFormatAvailable(can_include_format()) } == 0 {
        return None;
    }
    // SAFETY: the clipboard is open (caller holds an `OpenGuard`).
    let handle = unsafe { GetClipboardData(can_include_format()) };
    let block = LockedBlock::lock(handle)?;
    if block.size < size_of::<u32>() {
        return None;
    }
    // SAFETY: the locked block is at least four bytes; `read_unaligned` makes no
    // alignment assumption about the producer's allocation.
    Some(unsafe { block.ptr.cast::<u32>().read_unaligned() })
}

/// Reads the current clipboard text without waiting, mutating or modifying the clipboard.
///
/// Returns [`ReadOutcome::Skipped`] before opening the clipboard when a password manager
/// marked the content, and [`ReadOutcome::Busy`] when another process holds it.
#[must_use]
pub fn read_text() -> ReadOutcome {
    // SAFETY: `IsClipboardFormatAvailable` needs no open clipboard and takes a plain id.
    let excluded = unsafe {
        IsClipboardFormatAvailable(exclude_format()) != 0
            || IsClipboardFormatAvailable(viewer_ignore_format()) != 0
    };
    if let Some(reason) = skip_reason(excluded, None) {
        return ReadOutcome::Skipped(reason);
    }
    // SAFETY: as above.
    if unsafe { IsClipboardFormatAvailable(CF_UNICODETEXT) } == 0 {
        return ReadOutcome::NoText;
    }
    let Some(_open) = OpenGuard::open(std::ptr::null_mut()) else {
        return ReadOutcome::Busy;
    };
    // Re-check password-manager exclusion markers after acquiring the clipboard lock to
    // close the TOCTOU window between the pre-open check and `OpenClipboard`.
    // SAFETY: `IsClipboardFormatAvailable` takes plain format IDs and is valid while open.
    let excluded_locked = unsafe {
        IsClipboardFormatAvailable(exclude_format()) != 0
            || IsClipboardFormatAvailable(viewer_ignore_format()) != 0
    };
    if let Some(reason) = skip_reason(excluded_locked, read_can_include()) {
        return ReadOutcome::Skipped(reason);
    }
    // SAFETY: the clipboard is open for the lifetime of `_open`.
    let handle = unsafe { GetClipboardData(CF_UNICODETEXT) };
    let Some(block) = LockedBlock::lock(handle) else {
        return ReadOutcome::NoText;
    };
    let units = (block.size / size_of::<u16>()).min(MAX_READ_UNITS);
    // SAFETY: the block is at least `units * 2` bytes and stays locked until `block`
    // drops; global allocations are at least 8-byte aligned.
    let slice = unsafe { std::slice::from_raw_parts(block.ptr.cast::<u16>(), units) };
    let len = slice.iter().position(|&unit| unit == 0).unwrap_or(units);
    ReadOutcome::Text(String::from_utf16_lossy(&slice[..len]))
}

/// Places `text` on the clipboard as `CF_UNICODETEXT`, owned by `owner`.
///
/// `owner` must be a live window handle: `EmptyClipboard` with a null owner makes
/// `SetClipboardData` fail. The memory block follows the Win32 ownership rule: it is freed
/// here only when `SetClipboardData` did not accept it, never after a success.
pub fn write_text(owner: usize, text: &str) -> Result<(), WriteError> {
    let units: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let bytes = units.len() * size_of::<u16>();
    // SAFETY: plain allocation of `bytes` movable bytes; null means failure.
    let mem = unsafe { GlobalAlloc(GMEM_MOVEABLE, bytes) };
    if mem.is_null() {
        return Err(WriteError::Failed);
    }
    {
        let Some(block) = LockedBlock::lock(mem) else {
            // SAFETY: `mem` was never handed to the system.
            unsafe {
                GlobalFree(mem);
            }
            return Err(WriteError::Failed);
        };
        // SAFETY: the block holds at least `bytes` writable bytes and `units` holds exactly
        // that many; the regions cannot overlap.
        unsafe {
            std::ptr::copy_nonoverlapping(
                units.as_ptr().cast::<u8>(),
                block.ptr.cast::<u8>(),
                bytes,
            );
        }
    }
    let mut guard = None;
    for attempt in 0..WRITE_ATTEMPTS {
        guard = OpenGuard::open(owner as HWND);
        if guard.is_some() {
            break;
        }
        if attempt + 1 < WRITE_ATTEMPTS {
            std::thread::sleep(WRITE_RETRY_DELAY);
        }
    }
    let Some(_open) = guard else {
        // SAFETY: `mem` was never handed to the system.
        unsafe {
            GlobalFree(mem);
        }
        return Err(WriteError::Busy);
    };
    // SAFETY: the clipboard is open; `EmptyClipboard` takes ownership for `owner`.
    let accepted = unsafe { EmptyClipboard() } != 0
        // SAFETY: on success the system owns `mem`; it is freed below only on failure.
        && !unsafe { SetClipboardData(CF_UNICODETEXT, mem) }.is_null();
    if accepted {
        Ok(())
    } else {
        // SAFETY: `SetClipboardData` did not take ownership of `mem`.
        unsafe {
            GlobalFree(mem);
        }
        Err(WriteError::Failed)
    }
}

/// Whether Windows' own clipboard history (`Win+V`) is enabled for this user.
///
/// Read-only (`KEY_READ`); `None` when the value was never written (Windows default: off).
#[must_use]
pub fn windows_history_enabled() -> Option<bool> {
    let subkey = wide(r"Software\Microsoft\Clipboard");
    let value = wide("EnableClipboardHistory");
    let mut key: HKEY = std::ptr::null_mut();
    // SAFETY: `subkey` is NUL-terminated and `key` receives the opened handle.
    if unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            0,
            KEY_READ,
            &raw mut key,
        )
    } != 0
    {
        return None;
    }
    let mut kind = 0u32;
    let mut data = 0u32;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: the out pointers reference live locals sized as declared.
    let status = unsafe {
        RegQueryValueExW(
            key,
            value.as_ptr(),
            std::ptr::null(),
            &raw mut kind,
            (&raw mut data).cast::<u8>(),
            &raw mut size,
        )
    };
    // SAFETY: `key` was opened above and is closed exactly once.
    unsafe {
        RegCloseKey(key);
    }
    (status == 0 && kind == REG_DWORD).then_some(data != 0)
}

thread_local! {
    /// Update callback of the sink windows created on this thread. The window procedure only
    /// ever runs on its creating thread, so no synchronization is needed.
    static ON_UPDATE: Cell<Option<fn()>> = const { Cell::new(None) };
    /// Number of live `ClipboardListener` instances on this thread so dropping one monitor's
    /// sink window never clears the callback for remaining active sinks.
    static ACTIVE_LISTENERS: Cell<usize> = const { Cell::new(0) };
}

unsafe extern "system" fn sink_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_CLIPBOARDUPDATE {
        if let Some(callback) = ON_UPDATE.get() {
            callback();
        }
        return 0;
    }
    // SAFETY: forwards the original message arguments unchanged.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

/// Subscription to clipboard-change notifications for the lifetime of this value.
///
/// Must be created, used and dropped on one thread that pumps messages (the dock UI
/// thread). Dropping unregisters the listener and destroys the window.
#[derive(Debug)]
pub struct ClipboardListener {
    hwnd: HWND,
}

impl ClipboardListener {
    /// Registers a message-only sink window and subscribes it to clipboard updates.
    ///
    /// `on_update` runs on the calling thread for every `WM_CLIPBOARDUPDATE`.
    #[must_use]
    pub fn start(on_update: fn()) -> Option<Self> {
        let class_name = wide(SINK_CLASS_NAME);
        // SAFETY: all pointers reference live locals; an already-registered class is fine.
        unsafe {
            let class = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(sink_wnd_proc),
                lpszClassName: class_name.as_ptr(),
                ..std::mem::zeroed()
            };
            RegisterClassExW(&raw const class);
            let hwnd = CreateWindowExW(
                0,
                class_name.as_ptr(),
                std::ptr::null(),
                0,
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null(),
            );
            if hwnd.is_null() {
                return None;
            }
            ON_UPDATE.set(Some(on_update));
            if AddClipboardFormatListener(hwnd) == 0 {
                if ACTIVE_LISTENERS.get() == 0 {
                    ON_UPDATE.set(None);
                }
                DestroyWindow(hwnd);
                return None;
            }
            ACTIVE_LISTENERS.set(ACTIVE_LISTENERS.get().saturating_add(1));
            Some(Self { hwnd })
        }
    }

    /// Window handle usable as the clipboard owner for [`write_text`].
    #[must_use]
    pub fn owner(&self) -> usize {
        self.hwnd as usize
    }
}

impl Drop for ClipboardListener {
    fn drop(&mut self) {
        let remaining = ACTIVE_LISTENERS.get().saturating_sub(1);
        ACTIVE_LISTENERS.set(remaining);
        if remaining == 0 {
            ON_UPDATE.set(None);
        }
        // SAFETY: `hwnd` was created and registered by `start` on this thread.
        unsafe {
            RemoveClipboardFormatListener(self.hwnd);
            DestroyWindow(self.hwnd);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn password_manager_markers_always_skip_the_read() {
        assert_eq!(skip_reason(true, None), Some(SkipReason::Excluded));
        assert_eq!(skip_reason(true, Some(1)), Some(SkipReason::Excluded));
        assert_eq!(skip_reason(false, Some(0)), Some(SkipReason::NotInHistory));
    }

    #[test]
    fn unmarked_or_history_allowed_content_is_readable() {
        assert_eq!(skip_reason(false, None), None);
        assert_eq!(skip_reason(false, Some(1)), None);
        assert_eq!(skip_reason(false, Some(0xFFFF_FFFF)), None);
    }

    #[test]
    fn registered_formats_are_stable_distinct_ids() {
        let (exclude, viewer_ignore, include) = (
            exclude_format(),
            viewer_ignore_format(),
            can_include_format(),
        );
        assert!(
            exclude >= 0xC000 && viewer_ignore >= 0xC000 && include >= 0xC000,
            "registered range"
        );
        assert_ne!(exclude, viewer_ignore);
        assert_ne!(exclude, include);
        assert_ne!(viewer_ignore, include);
        assert_eq!(
            (exclude, viewer_ignore, include),
            (
                exclude_format(),
                viewer_ignore_format(),
                can_include_format()
            )
        );
    }

    #[test]
    fn listener_registers_on_a_message_window_and_releases_on_drop() {
        // The sink window is thread-affine; a private thread scopes it to this test.
        std::thread::spawn(|| {
            let listener = ClipboardListener::start(|| {}).expect("message-only sink window");
            assert_ne!(listener.owner(), 0);
            drop(listener);
            assert!(ON_UPDATE.get().is_none());
        })
        .join()
        .expect("listener test thread");
    }

    #[test]
    fn windows_history_lookup_is_read_only_and_tolerates_a_missing_value() {
        // Either state is valid on a test machine; the call must simply not fail or write.
        let _ = windows_history_enabled();
    }
}
