//! On-demand GPUI Settings binary (`OpenTaskBarSettings.exe`).
//!
//! Launched by `OpenTaskBar.exe` (or directly with optional `--settings` /
//! `--settings-widget <id>` / `--software-render` arguments) so the dock itself
//! compiles and ships without `gpui`, and closing Settings releases 100% of GPUI
//! RAM/VRAM back to Windows.

// Legacy lint debt in moved settings modules; new code must satisfy the workspace lints.
#![allow(clippy::duplicated_attributes)]
// Legacy Win32/GPUI FFI glue; new unsafe blocks must carry SAFETY comments.
#![allow(clippy::undocumented_unsafe_blocks)]
// Legacy lint debt in moved settings modules; new code must satisfy the workspace lints.
#![allow(clippy::bool_to_int_with_if)]
// Best-effort filesystem/registration cleanup; failures are intentionally ignored.
#![allow(clippy::let_underscore_must_use, clippy::let_underscore_untyped)]
#![cfg_attr(windows, windows_subsystem = "windows")]
// Two `syn` majors and two `windows` majors come from `gpui`; outside this crate's control.
#![allow(clippy::multiple_crate_versions)]
// Binary crate hosts pure settings/search helpers exercised by unit tests and `verification_suite`.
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

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();

    #[cfg(windows)]
    {
        platform::render_mode::apply_cli_args(&args);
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
    fn settings_main_keeps_palette_listener_alive() {
        let src = include_str!("main.rs");
        let prod = src.split("mod main_tests").next().unwrap_or(src);
        assert!(
            prod.contains(
                "let _palette_listener = opentaskbar_app::apply_startup_context(&settings);"
            ),
            "settings main must keep the PaletteListener guard alive for process lifetime"
        );
    }
}
