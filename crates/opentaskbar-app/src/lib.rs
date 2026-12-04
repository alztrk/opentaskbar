//! Shared zero-GPUI runtime library for OpenTaskBar (`OpenTaskBar.exe` dock and
//! `OpenTaskBarSettings.exe` companion Settings UI).
//!
//! Exposes the DirectComposition dock engine, design tokens/themes, Win32 platform layer,
//! widget catalog/runtime, native flyouts/menus, and companion Settings process launcher
//! without pulling `gpui` into the dock dependency graph.

// Legacy lint debt in this crate; new code must satisfy the workspace lints.
#![allow(clippy::duplicated_attributes)]
// Legacy Win32/DirectComposition FFI glue; new unsafe blocks must carry SAFETY comments.
#![allow(clippy::undocumented_unsafe_blocks)]
// Legacy lint debt in this crate; new code must satisfy the workspace lints.
#![allow(clippy::bool_to_int_with_if)]
// Best-effort flyout reposition and theme-pack installation: a failed attempt
// must never abort startup.
#![allow(clippy::let_underscore_must_use, clippy::let_underscore_untyped)]
// Two `syn` majors come from third-party build/proc-macro dependencies; the
// workspace dependency versions are outside this crate's control.
#![allow(clippy::multiple_crate_versions)]
// Internal unpublished workspace library (`publish = false`) extracted from the dock
// binary so `opentaskbar-settings` can reuse shared runtime modules without `gpui`
// leaking back into `opentaskbar-app`. Win32 `HWND` handles are raw pointers in
// `windows-sys`, and existing internal helpers were authored as binary-private items.
#![allow(
    clippy::implicit_hasher,
    clippy::missing_safety_doc,
    clippy::not_unsafe_ptr_arg_deref,
    clippy::result_unit_err,
    clippy::should_implement_trait
)]
// Library hosts pure policy/parser helpers exercised by unit tests and `verification_suite`.
#![allow(dead_code)]
// Tests exercise failure paths by design: `unwrap`/`expect`/`panic!` keep assertions
// terse, and `let _ = ...` is best-effort cleanup of temp files/directories.
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

// Bundled resource paths, anchored to the crate manifest instead of a chain of
// `../..`. The TypeScript-style `@/` equivalent for this repository; paths are
// relative to `resources/` at the repository root:
//   crate::resource!("themes/nord") -> &'static str            (runtime paths)
//   include_bytes!(concat!(crate::resource!("fonts/Inter-Bold.ttf")))
// `include_bytes!` cannot expand a wrapping `macro_rules!` directly, but it
// does accept a `concat!` whose argument is this macro.
#[cfg(windows)]
#[macro_export]
macro_rules! resource {
    ($path:literal) => {
        concat!(env!("CARGO_MANIFEST_DIR"), "/../../resources/", $path)
    };
}

#[cfg(windows)]
pub mod design;
#[cfg(windows)]
pub mod dock;
#[cfg(windows)]
pub mod platform;
#[cfg(windows)]
pub mod ui;
#[cfg(all(test, windows))]
#[path = "../tests/unit/verification_suite.rs"]
mod verification_suite;
#[cfg(windows)]
pub mod widgets;
#[cfg(windows)]
pub mod window_picker;

#[cfg(windows)]
pub fn enable_dpi_awareness() {
    use windows_sys::Win32::UI::HiDpi::{
        DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
    };
    // SAFETY: per-monitor V2 DPI awareness is safe to request once at process startup.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

/// Wires the native Search and Control Center flyouts to the same per-monitor
/// dock anchors as Start. The dock posts `WM_APP_SHELL_FLYOUT` from every open
/// path; this handler resolves the anchor on the UI thread and hands the actual
/// move to `reposition_flyout`, which runs it on a background worker.
///
/// Start is deliberately excluded: its verified-open hook stays in
/// `platform::start_menu_state::on_opened`, and each `FlyoutKind` owns its own
/// generation, so scheduling Search/CC never bumps (or is bumped by) Start.
/// `hwnd == 0` means the flyout HWND is not known yet; the worker discovers it.
#[cfg(windows)]
pub fn on_shell_flyout_opened(kind: opentaskbar_shell::flyout_reposition::FlyoutKind, hwnd: usize) {
    use opentaskbar_shell::flyout_reposition::{Anchor, FlyoutKind, reposition_flyout};

    if kind == FlyoutKind::Start {
        return;
    }
    let (left, top, right, bottom) = dock::shell_button_anchor_for(hwnd, kind);
    let anchor = Anchor {
        left,
        top,
        right,
        bottom,
    };
    let _ = reposition_flyout(kind, anchor, hwnd);
}

/// Single switch for native Start-flyout repositioning. PascalCase is the
/// legacy settings key; the snake_case key is canonical and defaults to on.
#[cfg(windows)]
pub fn native_flyout_reposition_enabled(
    settings: &opentaskbar_core::settings::DockSettings,
) -> bool {
    settings
        .extra
        .get("native_flyout_reposition")
        .or_else(|| settings.extra.get("NativeFlyoutReposition"))
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(true)
}

/// Applies the same value to both shell writers so a disabled setting cannot
/// leave the window-writer active while the reposition thread is stopped.
#[cfg(windows)]
pub fn apply_native_flyout_reposition(settings: &opentaskbar_core::settings::DockSettings) {
    let enabled = native_flyout_reposition_enabled(settings);
    opentaskbar_shell::flyout_writer::set_enabled(Some(enabled));
    opentaskbar_shell::flyout_reposition::set_enabled(Some(enabled));
}

/// Shared startup wiring for the Settings process and the dock process.
#[cfg(windows)]
#[must_use]
pub fn apply_startup_context(
    settings: &opentaskbar_core::settings::DockSettings,
) -> design::windows_palette::PaletteListener {
    let _ = platform::theme_packs::install_bundled();
    crate::design::theme::sync_from_settings(settings);
    design::windows_palette::install_listener()
}
