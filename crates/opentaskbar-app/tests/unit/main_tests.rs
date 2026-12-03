use std::path::Path;

#[test]
fn startup_paths_live_in_the_shared_localappdata_folder() {
    use opentaskbar_core::paths;

    let root = paths::shared_app_data_dir();
    assert_eq!(root.file_name().unwrap(), "OpenTaskbar");
    assert_eq!(paths::settings_path(), root.join("settings.json"));
    assert_eq!(
        paths::rust_log_path(),
        root.join("log.txt"),
        "Rust log must use the shared log.txt path"
    );
    assert_eq!(paths::theme_root(), root.join("Themes"));
    assert_eq!(
        paths::theme_root().file_name().unwrap(),
        Path::new("Themes").file_name().unwrap(),
        "uppercase T is required for reference theme-pack parity"
    );
}

#[test]
fn palette_listener_is_not_discarded_in_apply_startup_context() {
    let src = include_str!("../../src/lib.rs");
    let prod = src.split("#[cfg(test)]").next().unwrap_or(src);
    let discarded = ["let _ = ", "design::windows_palette::install_listener()"].concat();
    assert!(
        !prod.contains(&discarded),
        "apply_startup_context must not discard the PaletteListener guard"
    );
    assert!(
        prod.contains("-> design::windows_palette::PaletteListener"),
        "apply_startup_context must return PaletteListener"
    );
}

#[test]
fn main_exits_cleanly_after_teardown() {
    let src = include_str!("../../src/lib.rs");
    let prod = src.split("#[cfg(test)]").next().unwrap_or(src);
    assert!(
        prod.contains("platform::start_menu_state::uninstall_hook()"),
        "main must uninstall the start menu hook on exit"
    );
    assert!(
        prod.contains("platform::taskbar_pin_monitor::stop_watch()"),
        "main must stop the taskbar pin monitor on exit"
    );
    assert!(
        prod.contains("std::process::exit("),
        "main must terminate cleanly with std::process::exit after teardown"
    );
}
