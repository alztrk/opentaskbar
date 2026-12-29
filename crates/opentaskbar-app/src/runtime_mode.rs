//! Process-lifetime feature gates for Safe Mode and the individual
//! `--disable-hooks` / `--disable-widgets` / `--no-hide-taskbar` overrides.
//!
//! The settings snapshot is re-read from disk when the dock reloads, so
//! overrides must be re-applied after every reload. These gates are set once at
//! startup and only ever narrow capabilities; they are not a mutable policy.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use opentaskbar_core::settings::DockSettings;

use crate::startup_options::LaunchOptions;

static HOOKS_ENABLED: AtomicBool = AtomicBool::new(true);
static WIDGETS_ENABLED: AtomicBool = AtomicBool::new(true);
static OVERRIDES: OnceLock<LaunchOptions> = OnceLock::new();

/// Installs the session policy. Later calls are ignored: the first launch's
/// flags own the process lifetime.
pub(crate) fn install(launch: &LaunchOptions) {
    install_into(&OVERRIDES, &HOOKS_ENABLED, &WIDGETS_ENABLED, launch);
}

fn install_into(
    overrides: &OnceLock<LaunchOptions>,
    hooks_enabled: &AtomicBool,
    widgets_enabled: &AtomicBool,
    launch: &LaunchOptions,
) {
    if overrides.set(launch.clone()).is_ok() {
        hooks_enabled.store(launch.hooks_enabled(), Ordering::SeqCst);
        widgets_enabled.store(launch.widgets_enabled(), Ordering::SeqCst);
    }
}

pub(crate) fn hooks_enabled() -> bool {
    HOOKS_ENABLED.load(Ordering::SeqCst)
}

pub(crate) fn widgets_enabled() -> bool {
    WIDGETS_ENABLED.load(Ordering::SeqCst)
}

pub(crate) fn safe_mode() -> bool {
    OVERRIDES.get().is_some_and(|launch| launch.safe_mode)
}

/// Re-applies the session overrides after a settings reload. No-op before
/// `install` (tests and short-lived helper modes keep their caller's settings).
pub(crate) fn apply_overrides(settings: &mut DockSettings) {
    if let Some(launch) = OVERRIDES.get() {
        launch.apply_to_settings(settings);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_install_keeps_the_first_snapshot_and_feature_gates() {
        let overrides = OnceLock::new();
        let hooks_enabled = AtomicBool::new(true);
        let widgets_enabled = AtomicBool::new(true);
        let first = LaunchOptions {
            safe_mode: true,
            disable_hooks: true,
            disable_widgets: true,
            ..LaunchOptions::default()
        };
        let second = LaunchOptions::default();

        install_into(&overrides, &hooks_enabled, &widgets_enabled, &first);
        install_into(&overrides, &hooks_enabled, &widgets_enabled, &second);

        assert_eq!(overrides.get(), Some(&first));
        assert!(!hooks_enabled.load(Ordering::SeqCst));
        assert!(!widgets_enabled.load(Ordering::SeqCst));
    }
}
