//! OpenTaskBar product binary: the single shipped `OpenTaskBar.exe`.
//!
//! Dispatches `--settings` / `--settings-widget` invocations to the GPUI
//! Settings UI (`opentaskbar_settings`) and every other mode (icon worker,
//! `--restore`, update activation, default dock session) to the zero-GPUI
//! dock runtime (`opentaskbar_app::run`). Building with `--no-default-features`
//! drops the Settings UI and the whole `gpui` stack for a dock-only build.
#![cfg_attr(windows, windows_subsystem = "windows")]
// Two `syn` majors come from third-party build/proc-macro dependencies; the
// workspace dependency versions are outside this crate's control.
#![allow(clippy::multiple_crate_versions)]

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if opentaskbar_app::ui::settings_process::is_settings_cli_request(&args) {
        #[cfg(feature = "settings")]
        opentaskbar_settings::run(&args);
        #[cfg(not(feature = "settings"))]
        {
            opentaskbar_core::log::init(opentaskbar_core::paths::rust_log_path());
            opentaskbar_core::log::error(
                "Settings UI requested, but this build was compiled without the `settings` feature.",
            );
        }
        return;
    }
    opentaskbar_app::run(&args);
}
