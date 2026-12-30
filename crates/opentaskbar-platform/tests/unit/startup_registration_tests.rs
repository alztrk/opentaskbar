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
fn run_entry_repair_reports_write_failure() {
    let stale = r#""C:\Old\OpenTaskbar.exe""#;
    let current = r"C:\Apps\OpenTaskbar.exe";
    let failed = repair_run_registration(Some(stale), None, current, |_| false);
    assert!(!failed, "failed Run write must not be reported as repaired");

    let mut written = None;
    let repaired = repair_run_registration(Some(stale), None, current, |value| {
        written = Some(value.to_owned());
        true
    });
    assert!(repaired);
    assert_eq!(written.as_deref(), Some(r#""C:\Apps\OpenTaskbar.exe""#));
}

#[test]
fn run_entry_repair_skips_write_when_current() {
    let current = r"C:\Apps\OpenTaskbar.exe";
    let command = r#""C:\Apps\OpenTaskbar.exe""#;
    let mut called = false;
    // Already current: no repair write is attempted, so the outcome is success.
    assert!(repair_run_registration(
        Some(command),
        None,
        current,
        |_| {
            called = true;
            false
        }
    ));
    assert!(!called);
    // No existing Run value: nothing to repair.
    assert!(repair_run_registration(None, None, current, |_| {
        called = true;
        false
    }));
    assert!(!called);
    // Explicitly disabled startup: preserve the user's choice without writing.
    assert!(repair_run_registration(
        Some(command),
        Some(&[3, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8]),
        current,
        |_| {
            called = true;
            false
        }
    ));
    assert!(!called);
}

#[test]
fn startup_run_value_deletion_only_ignores_missing_values() {
    assert_eq!(delete_status_result(0), Ok(()));
    assert_eq!(delete_status_result(ERROR_FILE_NOT_FOUND), Ok(()));
    assert_eq!(
        delete_status_result(windows_sys::Win32::Foundation::ERROR_ACCESS_DENIED),
        Err(windows_sys::Win32::Foundation::ERROR_ACCESS_DENIED)
    );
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
    assert!(is_explicit_startup_approved_disabled(Some(&[
        3, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8
    ])));
    assert!(!is_explicit_startup_approved_disabled(Some(&[
        3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0
    ])));
    assert!(!is_explicit_startup_approved_disabled(Some(&[
        2, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8
    ])));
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
