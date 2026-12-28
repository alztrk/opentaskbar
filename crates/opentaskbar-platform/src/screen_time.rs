//! Event-driven foreground application tracking primitives and bounded app
//! identity/icon lookups for the Screen Time widget.
//!
//! No polling loop lives here: callers install [`ForegroundHookGuard`] on a UI
//! thread with a message pump, handle the posted `HWND` on arrival, and query
//! [`idle_millis`] on demand.

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::{LazyLock, Mutex};

use windows_sys::Win32::Foundation::{HANDLE, HWND};
use windows_sys::Win32::System::SystemInformation::GetTickCount;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, PostMessageW};

use super::icon_cache::{self, RawIcon};
use super::pins;
use super::win32_ex;

const EVENT_SYSTEM_FOREGROUND: u32 = 0x0003;
const OBJID_WINDOW: i32 = 0;
const WINEVENT_OUTOFCONTEXT: u32 = 0x0000;
const IDENTITY_CACHE_MAX: usize = 128;

/// System shell / lock / overlay host executables that represent transient shell
/// surfaces rather than user applications.
const IGNORED_SYSTEM_EXES: &[&str] = &[
    "lockapp.exe",
    "logonui.exe",
    "searchhost.exe",
    "searchapp.exe",
    "startmenuexperiencehost.exe",
    "shellexperiencehost.exe",
    "screenclippinghost.exe",
    "textinputhost.exe",
    "credentialuibroker.exe",
    "consent.exe",
];

type WinEventProc = unsafe extern "system" fn(
    hook: HANDLE,
    event: u32,
    hwnd: HWND,
    id_object: i32,
    id_child: i32,
    event_thread: u32,
    event_time: u32,
);

#[link(name = "user32")]
unsafe extern "system" {
    fn SetWinEventHook(
        event_min: u32,
        event_max: u32,
        hmod_win_event_proc: HANDLE,
        pfn_win_event_proc: Option<WinEventProc>,
        id_process: u32,
        id_thread: u32,
        dw_flags: u32,
    ) -> HANDLE;
    fn UnhookWinEvent(h_win_event_hook: HANDLE) -> i32;
}

static HOOK_TARGET_HWND: AtomicUsize = AtomicUsize::new(0);
static HOOK_TARGET_MSG: AtomicU32 = AtomicU32::new(0);

/// Resolved foreground application grouped by normalized executable path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForegroundAppIdentity {
    /// Canonical lowercase executable key used for grouping.
    pub exe_key: String,
    /// Full executable path preserving original casing for icon extraction.
    pub exe_path: String,
    /// User-facing display name resolved through the same pipeline as dock pins.
    pub display_name: String,
    /// Optional packaged shell target (`shell:AppsFolder\<AUMID>`) for icon lookup.
    pub icon_spec: Option<String>,
}

/// RAII handle for an active `EVENT_SYSTEM_FOREGROUND` WinEvent hook.
///
/// The hook callback performs zero blocking work: it only posts `(hwnd, 0)` to
/// the owning UI window so all process queries run asynchronously on the normal
/// message queue.
#[derive(Debug)]
pub struct ForegroundHookGuard {
    hook: HANDLE,
    target_hwnd: usize,
}

impl Drop for ForegroundHookGuard {
    fn drop(&mut self) {
        if !self.hook.is_null() {
            // SAFETY: `self.hook` came from `SetWinEventHook` on this thread and is
            // unhooked exactly once here.
            unsafe {
                let _ = UnhookWinEvent(self.hook);
            }
            self.hook = std::ptr::null_mut();
        }
        let _ = HOOK_TARGET_HWND.compare_exchange(
            self.target_hwnd,
            0,
            Ordering::Release,
            Ordering::Relaxed,
        );
    }
}

unsafe extern "system" fn foreground_win_event_proc(
    _hook: HANDLE,
    event: u32,
    hwnd: HWND,
    id_object: i32,
    _id_child: i32,
    _event_thread: u32,
    _event_time: u32,
) {
    if event != EVENT_SYSTEM_FOREGROUND || id_object != OBJID_WINDOW {
        return;
    }
    let target = HOOK_TARGET_HWND.load(Ordering::Acquire);
    let msg = HOOK_TARGET_MSG.load(Ordering::Acquire);
    if target == 0 || msg == 0 {
        return;
    }
    // SAFETY: `PostMessageW` is asynchronous and safe to call from an out-of-context
    // WinEvent callback; invalid HWNDs are rejected cleanly by the OS.
    unsafe {
        let _ = PostMessageW(target as HWND, msg, hwnd as usize, 0);
    }
}

/// Installs an out-of-context foreground window hook that posts `message` with
/// `wparam = foreground_hwnd` to `target_hwnd`. Call on the UI thread that owns
/// `target_hwnd`.
pub fn install_foreground_hook(target_hwnd: usize, message: u32) -> Option<ForegroundHookGuard> {
    if target_hwnd == 0 || message == 0 {
        return None;
    }
    HOOK_TARGET_MSG.store(message, Ordering::Release);
    HOOK_TARGET_HWND.store(target_hwnd, Ordering::Release);
    // SAFETY: out-of-context hook with a non-panicking callback bound to this UI thread.
    let hook = unsafe {
        SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            std::ptr::null_mut(),
            Some(foreground_win_event_proc),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        )
    };
    if hook.is_null() {
        let _ =
            HOOK_TARGET_HWND.compare_exchange(target_hwnd, 0, Ordering::Release, Ordering::Relaxed);
        return None;
    }
    Some(ForegroundHookGuard { hook, target_hwnd })
}

/// Reject stale posted events after the owning window disables tracking.
#[must_use]
pub fn is_hook_owner(hwnd: usize) -> bool {
    hwnd != 0 && HOOK_TARGET_HWND.load(Ordering::Acquire) == hwnd
}

/// Returns the current foreground window handle (`0` when none). Used once on
/// startup or resume so the tracker does not wait for the next switch to know
/// which app is already focused.
#[must_use]
pub fn current_foreground_hwnd() -> usize {
    // SAFETY: `GetForegroundWindow` is a stateless user32 query.
    unsafe { GetForegroundWindow() as usize }
}

/// Elapsed milliseconds since the last keyboard or mouse input event.
#[must_use]
pub fn idle_millis() -> Option<u64> {
    let mut info = LASTINPUTINFO {
        cbSize: size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    // SAFETY: `info` has `cbSize` initialized to its exact struct size.
    if unsafe { GetLastInputInfo(&raw mut info) } == 0 {
        return None;
    }
    // Both timestamps are 32-bit tick counts; wrapping subtraction survives 49.7-day rollover.
    // SAFETY: `GetTickCount` is a stateless kernel32 tick query.
    let now = unsafe { GetTickCount() };
    Some(u64::from(now.wrapping_sub(info.dwTime)))
}

/// Windows-compatible case folding for path grouping keys.
///
/// Uses the invariant locale lowercase mapping so non-ASCII case variants
/// (for example `C:\Dossiers\Éditeur\App.exe` and `...\éditeur\app.exe`)
/// collapse to the same key, matching Windows' case-insensitive filesystem
/// semantics rather than ASCII-only folding.
fn windows_lowercase(text: &str) -> String {
    if text.is_ascii() {
        return text.to_ascii_lowercase();
    }
    use windows_sys::Win32::Globalization::{
        LCMAP_LOWERCASE, LCMapStringEx, LOCALE_NAME_INVARIANT,
    };
    let source: Vec<u16> = text.encode_utf16().collect();
    let Ok(source_len) = i32::try_from(source.len()) else {
        return text.to_lowercase();
    };
    if source_len == 0 {
        return String::new();
    }
    // SAFETY: `source` holds `source_len` initialized UTF-16 code units; a null
    // destination with `cchdest == 0` only queries the required output length.
    let required = unsafe {
        LCMapStringEx(
            LOCALE_NAME_INVARIANT,
            LCMAP_LOWERCASE,
            source.as_ptr(),
            source_len,
            std::ptr::null_mut(),
            0,
            std::ptr::null(),
            std::ptr::null(),
            0,
        )
    };
    let Ok(required_len) = usize::try_from(required) else {
        return text.to_lowercase();
    };
    if required_len == 0 {
        return text.to_lowercase();
    }
    let Ok(required_len_i32) = i32::try_from(required_len) else {
        return text.to_lowercase();
    };
    let mut mapped = vec![0u16; required_len];
    // SAFETY: both source and destination buffers are initialized/owned for
    // their declared lengths, and `LCMapStringEx` writes at most `required_len`
    // UTF-16 code units into `mapped`.
    let written = unsafe {
        LCMapStringEx(
            LOCALE_NAME_INVARIANT,
            LCMAP_LOWERCASE,
            source.as_ptr(),
            source_len,
            mapped.as_mut_ptr(),
            required_len_i32,
            std::ptr::null(),
            std::ptr::null(),
            0,
        )
    };
    let Ok(written_len) = usize::try_from(written) else {
        return text.to_lowercase();
    };
    if written_len == 0 {
        return text.to_lowercase();
    }
    String::from_utf16_lossy(&mapped[..written_len])
}

/// Normalizes an executable path into a stable case-insensitive grouping key.
#[must_use]
pub fn normalize_exe_key(exe_path: &str) -> String {
    let trimmed = exe_path.trim().trim_matches('"');
    let stripped = trimmed
        .strip_prefix(r"\\?\")
        .or_else(|| trimmed.strip_prefix(r"\??\"))
        .unwrap_or(trimmed);
    windows_lowercase(&stripped.replace('/', "\\"))
}

/// Returns `true` when `exe_path` points to a transient OS shell or lock host
/// that should not be counted as user application screen time.
#[must_use]
pub fn is_ignored_system_exe(exe_path: &str) -> bool {
    let normalized = normalize_exe_key(exe_path);
    let Some(file_name) = normalized.rsplit('\\').next() else {
        return true;
    };
    file_name.is_empty() || IGNORED_SYSTEM_EXES.contains(&file_name)
}

/// Fallback display name when shell/package metadata is unavailable: title-cases
/// the executable stem just like dock slots do.
#[must_use]
pub fn fallback_exe_display_name(exe_path: &str) -> String {
    let stem = Path::new(exe_path)
        .file_stem()
        .and_then(|s| s.to_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(exe_path);
    let mut chars = stem.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

static IDENTITY_CACHE: LazyLock<Mutex<HashMap<String, ForegroundAppIdentity>>> =
    LazyLock::new(|| Mutex::new(HashMap::with_capacity(32)));

/// Resolves executable path, display name, and optional packaged icon target for
/// `exe_path` through the same pin/package resolution helpers used by the dock.
/// Results are memoized in a bounded cache (`<= 128` entries).
#[must_use]
pub fn resolve_app_identity_for_exe(exe_path: &str) -> Option<ForegroundAppIdentity> {
    let trimmed = exe_path.trim().trim_matches('"');
    if trimmed.is_empty() || is_ignored_system_exe(trimmed) {
        return None;
    }
    let exe_key = normalize_exe_key(trimmed);
    if let Ok(cache) = IDENTITY_CACHE.lock()
        && let Some(hit) = cache.get(&exe_key)
    {
        return Some(hit.clone());
    }

    let (display_name, icon_spec) = if let Some(aumid) = pins::resolve_windowsapps_aumid(trimmed) {
        let icon_spec = Some(format!("shell:AppsFolder\\{aumid}"));
        let name = pins::resolve_packaged_app(&aumid)
            .map(|pin| pin.name)
            .or_else(|| pins::registered_app_name(&aumid))
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| fallback_exe_display_name(trimmed));
        (name, icon_spec)
    } else if let Some(pin) = pins::pin_from_path(trimmed) {
        let name = if pin.name.trim().is_empty() {
            fallback_exe_display_name(trimmed)
        } else {
            pin.name
        };
        let icon_spec = if pin.icon_source.eq_ignore_ascii_case(trimmed) {
            None
        } else {
            Some(pin.icon_source)
        };
        (name, icon_spec)
    } else {
        (fallback_exe_display_name(trimmed), None)
    };

    let identity = ForegroundAppIdentity {
        exe_key: exe_key.clone(),
        exe_path: trimmed.to_owned(),
        display_name,
        icon_spec,
    };
    if let Ok(mut cache) = IDENTITY_CACHE.lock() {
        if cache.len() >= IDENTITY_CACHE_MAX {
            cache.clear();
        }
        cache.insert(exe_key, identity.clone());
    }
    Some(identity)
}

/// Resolves a foreground window handle to a tracked application identity,
/// returning `None` for OpenTaskbar itself, transient shell overlays, lock
/// screens, or inaccessible handles.
#[must_use]
pub fn resolve_foreground_app(hwnd: usize) -> Option<ForegroundAppIdentity> {
    if hwnd == 0 {
        return None;
    }
    let exe_path = opentaskbar_shell::tracker::foreground_executable(hwnd)?;
    if win32_ex::is_shell_overlay_for(hwnd, &exe_path) {
        return None;
    }
    resolve_app_identity_for_exe(&exe_path)
}

/// Drops the in-memory app identity cache when the Screen Time widget is turned off.
pub fn release_identity_cache() {
    if let Ok(mut cache) = IDENTITY_CACHE.lock() {
        cache.clear();
        cache.shrink_to_fit();
    }
}

/// Non-blocking icon lookup safe for the UI/paint thread (never extracts on cache miss).
#[must_use]
pub fn cached_app_icon(exe_path: &str, icon_spec: Option<&str>) -> Option<RawIcon> {
    icon_spec
        .and_then(icon_cache::try_dock_icon)
        .or_else(|| icon_cache::try_dock_icon(exe_path))
}

/// Resolve the preferred shell source and executable through the dock worker.
#[must_use]
pub fn extract_app_icon_cached(exe_path: &str, icon_spec: Option<&str>) -> Option<RawIcon> {
    let specs: Vec<_> = icon_spec
        .into_iter()
        .chain([exe_path])
        .map(str::to_owned)
        .collect();
    icon_cache::resolve_first_valid(&specs, icon_cache::ICON_PX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_exe_key_handles_slashes_quotes_and_case() {
        assert_eq!(
            normalize_exe_key(r#" "C:/Program Files/Code/Code.exe" "#),
            r"c:\program files\code\code.exe"
        );
        assert_eq!(
            normalize_exe_key(r"\\?\C:\Apps\Editor.EXE"),
            r"c:\apps\editor.exe"
        );
    }

    #[test]
    fn normalize_exe_key_groups_non_ascii_case_variants() {
        let upper = normalize_exe_key(r"C:\Program Files\Éditeur\Диспетчер\App.EXE");
        let lower = normalize_exe_key(r"c:\program files\éditeur\диспетчер\app.exe");
        assert_eq!(upper, lower);
        assert_eq!(upper, r"c:\program files\éditeur\диспетчер\app.exe");
    }

    #[test]
    fn ignored_system_exes_exclude_lock_and_shell_hosts_only() {
        assert!(is_ignored_system_exe(r"C:\System\LockApp.exe"));
        assert!(is_ignored_system_exe(
            r"C:\System\StartMenuExperienceHost.exe"
        ));
        assert!(is_ignored_system_exe(""));
        assert!(!is_ignored_system_exe(r"C:\Apps\Code.exe"));
        assert!(!is_ignored_system_exe(r"C:\Apps\Browser.exe"));
    }

    #[test]
    fn fallback_display_name_capitalizes_stem() {
        assert_eq!(fallback_exe_display_name(r"C:\Apps\code.exe"), "Code");
        assert_eq!(
            fallback_exe_display_name(r"C:\Apps\Terminal.exe"),
            "Terminal"
        );
        assert_eq!(fallback_exe_display_name(""), "");
    }

    #[test]
    fn install_hook_rejects_zero_target_or_message() {
        assert!(install_foreground_hook(0, 0x8000).is_none());
        assert!(install_foreground_hook(1234, 0).is_none());
    }
}
