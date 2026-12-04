//! OpenTaskBar dock entry point (`OpenTaskBar.exe`, zero-GPUI DirectComposition binary).
//!
//! Modes:
//! - `--extract-icons`: short-lived icon extractor worker (zero log/mutex/UI).
//! - `--settings` / `--settings-widget`: forwards to sibling `OpenTaskBarSettings.exe` and exits.
//! - `--restore`: restores Explorer's taskbar from the recovery journal and exits.
//! - default: acquires single-instance lock, loads settings, and runs the native dock.
//!
//! All data locations go through the `opentaskbar_core::paths` contract; the
//! settings/cfg workstream's shared `%LOCALAPPDATA%\OpenTaskbar` layout is
//! compiled into this crate.
#![cfg_attr(windows, windows_subsystem = "windows")]
// Two `syn` majors come from third-party build/proc-macro dependencies; the
// workspace dependency versions are outside this crate's control.
#![allow(clippy::multiple_crate_versions)]
// Tests exercise failure paths by design: `unwrap`/`expect`/`panic!` keep assertions
// terse, and `let _ = ...` is best-effort cleanup of temp files/directories.
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

#[cfg(windows)]
use opentaskbar_app::{
    apply_native_flyout_reposition, apply_startup_context, design, dock, enable_dpi_awareness,
    platform, ui,
};

/// Cheap, non-blocking shell-change callback for the WinEvent watcher.
#[cfg(windows)]
fn on_shell_change() {
    opentaskbar_core::log::event("ShellChanged", &[]);
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();

    #[cfg(windows)]
    {
        platform::render_mode::apply_cli_args(&args);
        if let Some(arg) = args
            .iter()
            .find(|a| a.starts_with("--update") || a.starts_with("action=update"))
            && platform::toast::handle_activation_argument(arg)
        {
            return;
        }
        if args.iter().any(|a| a == platform::icon_cache::WORKER_ARG) {
            platform::icon_cache::run_worker();
            return;
        }
        if args.iter().any(|a| a == "--restore") {
            opentaskbar_shell::taskbar::restore_from_journal();
            return;
        }
        if ui::settings_process::is_settings_cli_request(&args) {
            opentaskbar_core::log::init(opentaskbar_core::paths::rust_log_path());
            let ok = ui::settings_process::forward_settings_cli(&args);
            std::process::exit(i32::from(!ok));
        }
        enable_dpi_awareness();
    }

    opentaskbar_core::log::init(opentaskbar_core::paths::rust_log_path());

    // Never restore Explorer from the hook: it can run on worker threads (no COM apartment) while the
    // dock is still alive, which unregisters a live AppBar and clears the recovery journal. The main
    // thread handles restoration after `dock::run` unwinds; other threads are left to the watchdog.
    std::panic::set_hook(Box::new(|info| {
        opentaskbar_core::log::error(format!("PANIC: {info}"));
    }));

    #[cfg(windows)]
    {
        let Some(_lock) = opentaskbar_core::single_instance::SingleInstance::acquire(
            opentaskbar_core::single_instance::MUTEX_NAME,
        ) else {
            opentaskbar_core::log::info("Another OpenTaskBar instance is already running.");
            return;
        };

        if opentaskbar_shell::journal::has_pending() {
            opentaskbar_shell::taskbar::restore_from_journal();
        }

        let settings =
            opentaskbar_core::settings::load_from(&opentaskbar_core::paths::settings_path());
        opentaskbar_core::i18n::init(Some(&settings.language));
        design::fonts::apply_settings(&settings);
        let _palette_listener = apply_startup_context(&settings);
        platform::startup_registration::sync_on_startup(false, false);
        opentaskbar_shell::watchdog::arm();
        apply_native_flyout_reposition(&settings);
        // UNCLOAKED Start flyout: pin it above the dock Start button. If the
        // reposition thread cannot anchor it, `evaluate_auto_hide` hides the dock.
        platform::start_menu_state::on_opened(|hwnd, dock_hwnd| {
            // Invalidate the previous anchor first, even when no dock anchor is
            // available yet, so cached anchored state never hides a fresh menu.
            opentaskbar_shell::flyout_reposition::mark_opened();
            // Multi-monitor: prefer the dock that was actually clicked. Its
            // press-time button rect (published by `toggle_start_menu`) wins
            // over a monitor guess from the Start window.
            let (left, top, right, bottom) = dock::start_button_anchor_for_dock(hwnd, dock_hwnd);
            if right <= left || bottom <= top {
                return false;
            }
            let anchor = opentaskbar_shell::flyout_reposition::Anchor {
                left,
                top,
                right,
                bottom,
            };
            opentaskbar_shell::flyout_reposition::reposition_start(anchor, hwnd)
        });
        // Wake hidden docks the instant Start opens/closes (WS-D): registered
        // before installing the WinEvent hooks so no initial transition is lost,
        // and covers elevated fullscreen apps whose UIPI block stops the LL hook.
        platform::start_menu_state::on_state_changed(dock::notify_start_menu_state_changed);
        platform::start_menu_state::install_hook();
        platform::taskbar_pin_monitor::start_watch();
        // Only start the WinRT radio poll loop when the Quick Settings widget can
        // read it; `radio::set_monitor_enabled` toggles it on settings reload.
        if settings.is_widget_enabled("quicksettings") {
            platform::radio::install_state_monitor();
        }
        opentaskbar_shell::session::install_shell_hooks(on_shell_change);
        // Non-blocking background update watcher: checks on startup and periodically,
        // applying silently via the native updater when AutoUpdate is enabled or
        // showing an Action Center toast otherwise.
        platform::update::start_background_watcher();
        opentaskbar_core::log::info("Starting OpenTaskBar hybrid dock.");
        let panicked = std::panic::catch_unwind(|| dock::run(settings)).is_err();
        // `end_replacement` restores the native taskbar first and only then
        // publishes the verified clean-exit signal to the watchdog.
        opentaskbar_shell::taskbar::end_replacement();
        if panicked {
            opentaskbar_core::log::error(
                "Dock panicked on the UI thread; restoring taskbar from journal.",
            );
            opentaskbar_shell::taskbar::restore_from_journal();
        }
        platform::start_menu_state::uninstall_hook();
        platform::taskbar_pin_monitor::stop_watch();
        drop(_palette_listener);
        drop(_lock);
        std::process::exit(i32::from(panicked));
    }
}
