//! On-demand GPUI Settings UI library (`opentaskbar_settings`).
//!
//! Hosts the full GPUI Settings window. The product binary
//! (`crates/opentaskbar` -> `OpenTaskBar.exe`) dispatches `--settings` /
//! `--settings-widget` invocations to [`run`], and the dock spawns a separate
//! `--settings` process so closing Settings releases 100% of GPUI RAM/VRAM back
//! to Windows. Building the product binary with `--no-default-features` drops
//! this crate (and `gpui`) entirely for a dock-only fast build.

// Legacy lint debt in moved settings modules; new code must satisfy the workspace lints.
#![allow(clippy::duplicated_attributes)]
// Legacy Win32/GPUI FFI glue; new unsafe blocks must carry SAFETY comments.
#![allow(clippy::undocumented_unsafe_blocks)]
// Legacy lint debt in moved settings modules; new code must satisfy the workspace lints.
#![allow(clippy::bool_to_int_with_if)]
// Best-effort filesystem/registration cleanup; failures are intentionally ignored.
#![allow(clippy::let_underscore_must_use, clippy::let_underscore_untyped)]
// Two `syn` majors and two `windows` majors come from `gpui`; outside this crate's control.
#![allow(clippy::multiple_crate_versions)]
// Library crate hosts pure settings/search helpers exercised by unit tests and `verification_suite`.
#![allow(dead_code)]
// Tests exercise failure paths by design: `unwrap`/`expect`/`panic!` keep assertions
// terse, and `let _ = ...` is best-effort cleanup of temp files/directories.
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

#[cfg(windows)]
pub(crate) use opentaskbar_app::{design, dock, platform, widgets};

#[cfg(windows)]
mod assets;
#[cfg(windows)]
mod ui;
#[cfg(all(test, windows))]
#[path = "../tests/unit/verification_suite.rs"]
mod verification_suite;

/// Runs the Settings window: applies render mode, DPI awareness, logging, the
/// panic hook, settings/i18n/fonts, and the palette listener, then opens the
/// GPUI Settings window and blocks until it closes.
pub fn run(args: &[String]) {
    #[cfg(windows)]
    {
        platform::render_mode::apply_cli_args(args);
        opentaskbar_app::enable_dpi_awareness();
        opentaskbar_core::log::init(opentaskbar_core::paths::rust_log_path());
        std::panic::set_hook(Box::new(|info| {
            opentaskbar_core::log::error(format!("SETTINGS PANIC: {info}"));
        }));
        let settings =
            opentaskbar_core::settings::load_from(&opentaskbar_core::paths::settings_path());
        opentaskbar_core::i18n::init(Some(&settings.language));
        design::fonts::apply_settings(&settings);
        let _palette_listener = opentaskbar_app::apply_startup_context(&settings);
        ui::settings::run_settings_window();
        drop(_palette_listener);
    }

    #[cfg(not(windows))]
    {
        let _ = args;
    }
}

#[cfg(all(test, windows))]
mod main_tests {
    #[test]
    fn settings_run_keeps_palette_listener_alive() {
        let src = include_str!("lib.rs");
        let prod = src.split("mod main_tests").next().unwrap_or(src);
        assert!(
            prod.contains(
                "let _palette_listener = opentaskbar_app::apply_startup_context(&settings);"
            ),
            "settings run must keep the PaletteListener guard alive for process lifetime"
        );
    }
}
