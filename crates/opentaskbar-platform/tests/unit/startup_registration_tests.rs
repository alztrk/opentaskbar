use super::*;

#[test]
fn run_commands_parse_quoted_and_unquoted_paths() {
    assert_eq!(
        parse_run_command(r#""C:\Program Files\OpenTaskbar\OpenTaskbar.exe" --flag"#),
        (
            Some(r"C:\Program Files\OpenTaskbar\OpenTaskbar.exe".to_owned()),
            "--flag".to_owned()
        )
    );
    assert_eq!(
        parse_run_command(r"C:\Program Files\OpenTaskbar\OpenTaskbar.exe --flag"),
        (
            Some(r"C:\Program Files\OpenTaskbar\OpenTaskbar.exe".to_owned()),
            "--flag".to_owned()
        )
    );
    assert_eq!(parse_run_command(""), (None, String::new()));
}

#[test]
fn shortcut_targets_expand_environment_variables() {
    assert_eq!(
        expand_env_with(r"%LOCALAPPDATA%\OpenTaskbar\OpenTaskbar.exe", |name| {
            (name == "LOCALAPPDATA").then(|| r"C:\Users\Test\AppData\Local".to_owned())
        }),
        r"C:\Users\Test\AppData\Local\OpenTaskbar\OpenTaskbar.exe"
    );
    assert_eq!(
        expand_env_with("%MISSING%-kept", |_| None),
        "%MISSING%-kept"
    );
    assert_eq!(expand_env_with("100%%", |_| None), "100%%");
}

#[test]
fn version_tuples_compare_component_wise() {
    assert!((0, 1, 2, 0) < (0, 1, 3, 0));
    assert!((1, 0, 0, 0) > (0, 9, 9, 9));
    assert!((1, 0, 0, 0) >= (1, 0, 0, 0));
}

#[test]
fn sync_all_is_safe_to_call_repeatedly() {
    // The real registry path must be idempotent and never panic, even when
    // the current executable is the test runner (not a startup target).
    let _ = sync_all();
    let _ = sync_all();
}

#[test]
fn startup_approved_flag_uses_low_bit() {
    assert!(is_startup_approved_enabled(None));
    assert!(is_startup_approved_enabled(Some(&[2, 0, 0, 0])));
    assert!(!is_startup_approved_enabled(Some(&[3, 0, 0, 0])));
    assert!(is_startup_path(r"C:\Apps\OpenTaskbar-1.exe"));
    assert!(!is_startup_path(r"C:\Apps\Other.exe"));
}

#[test]
fn startup_paths_with_multibyte_stems_do_not_panic() {
    // `ğ` occupies bytes 10..12, so a naive `name[..11]` slice panics here.
    assert!(!is_startup_path(r"C:\Apps\OpenTaskbağ.exe"));
    assert!(!is_startup_path(r"C:\Apps\OpenTaskbarğ.exe"));
    assert!(!is_startup_path(r"C:\Apps\OpenTaskb.exe"));
    assert!(!is_startup_path("C:\\Apps\\OpenTaskba\u{0131}.exe"));
    assert!(is_startup_path(r"C:\Apps\OPENTASKBAR.exe"));
    assert!(is_startup_path(r"C:\Apps\OpenTaskbar-2.exe"));
    assert!(!is_startup_path(r"C:\Apps\OpenTaskbarX.exe"));
}

#[test]
fn settings_executables_are_rejected_directly_but_resolve_to_valid_dock_targets() {
    use crate::settings_exe::{is_settings_executable, resolve_dock_executable};

    // Never register the companion Settings executable itself in HKCU\...\Run.
    assert!(!is_startup_path(r"C:\Apps\OpenTaskBarSettings.exe"));
    assert!(!is_startup_path(r"C:\Apps\OpenTaskbarSettings-x64.exe"));
    assert!(!is_startup_path(r"C:\Apps\OpenTaskbarSettings-x86.exe"));
    assert!(is_settings_executable(Path::new(
        r"C:\Apps\OpenTaskBarSettings.exe"
    )));
    assert!(is_settings_executable(Path::new(
        r"C:\Apps\OpenTaskbarSettings-x64.exe"
    )));
    assert!(is_settings_executable(Path::new(
        r"C:\Apps\OpenTaskbarSettings-x86.exe"
    )));
    assert!(!is_settings_executable(Path::new(
        r"C:\Apps\OpenTaskBar.exe"
    )));
    assert!(!is_settings_executable(Path::new(
        r"C:\Apps\OpenTaskbar-x64.exe"
    )));

    struct TempDir(PathBuf);
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = TempDir(
        std::env::temp_dir().join(format!("ot-startup-resolve-{}-{nanos}", std::process::id())),
    );
    std::fs::create_dir_all(&dir.0).expect("create temp dir");

    let cases = [
        ("OpenTaskBarSettings.exe", "OpenTaskBar.exe"),
        ("OpenTaskbarSettings-x64.exe", "OpenTaskbar-x64.exe"),
        ("OpenTaskbarSettings-x86.exe", "OpenTaskbar-x86.exe"),
    ];
    for (settings_name, dock_name) in cases {
        let settings_path = dir.0.join(settings_name);
        let dock_path = dir.0.join(dock_name);
        std::fs::write(&settings_path, b"MZ").expect("write settings stub");
        std::fs::write(&dock_path, b"MZ").expect("write dock stub");

        let resolved = resolve_dock_executable(&settings_path);
        assert_eq!(resolved, dock_path);
        assert!(is_startup_path(&resolved.to_string_lossy()));
        assert!(is_valid_startup_executable(
            &resolved.to_string_lossy(),
            None
        ));

        // Dock executables resolve to themselves unchanged and remain valid startup targets.
        assert_eq!(resolve_dock_executable(&dock_path), dock_path);
        assert!(is_valid_startup_executable(
            &dock_path.to_string_lossy(),
            None
        ));
    }
}
