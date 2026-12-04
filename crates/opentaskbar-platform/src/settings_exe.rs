//! Sibling-executable contract between the dock (`OpenTaskBar.exe`) and the
//! companion GPUI Settings binary (`OpenTaskBarSettings.exe` plus its
//! architecture-suffixed staging/portable variants).
//!
//! Startup registration, toast activation, and the in-place updater must always
//! target the dock executable even when the current process is the Settings
//! companion, so the resolution lives in this crate instead of the app crate's
//! settings-process launcher.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// Returns `true` when `path` points to a companion Settings executable
/// (`OpenTaskBarSettings.exe`, `OpenTaskbarSettings-x64.exe`, or `OpenTaskbarSettings-x86.exe`).
#[must_use]
pub fn is_settings_executable(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(OsStr::to_str) else {
        return false;
    };
    let lower = name.to_ascii_lowercase();
    lower == "opentaskbarsettings.exe"
        || lower == "opentaskbarsettings-x64.exe"
        || lower == "opentaskbarsettings-x86.exe"
}

/// Resolves the dock executable corresponding to `current_exe`.
///
/// When called from the companion Settings executable (`OpenTaskBarSettings.exe` or
/// `OpenTaskbarSettings-{x64,x86}.exe`), returns the sibling dock executable in the
/// same directory. Otherwise returns `current_exe` unchanged.
#[must_use]
pub fn resolve_dock_executable(current_exe: &Path) -> PathBuf {
    let Some(name) = current_exe.file_name().and_then(OsStr::to_str) else {
        return current_exe.to_path_buf();
    };
    let lower = name.to_ascii_lowercase();
    let Some(dir) = current_exe.parent() else {
        return current_exe.to_path_buf();
    };
    if lower == "opentaskbarsettings.exe" {
        for candidate in ["OpenTaskBar.exe", "OpenTaskbar.exe"] {
            let path = dir.join(candidate);
            if path.is_file() {
                return path;
            }
        }
        return dir.join("OpenTaskBar.exe");
    }
    for suffix in ["-x64.exe", "-x86.exe"] {
        if lower == format!("opentaskbarsettings{suffix}") {
            return dir.join(format!("OpenTaskbar{suffix}"));
        }
    }
    current_exe.to_path_buf()
}
