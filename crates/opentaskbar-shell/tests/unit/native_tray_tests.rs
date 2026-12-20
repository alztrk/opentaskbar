use super::*;

#[test]
#[ignore = "requires an interactive Windows 11 desktop with a visible XAML taskbar"]
fn interactive_native_start_is_recognized() {
    let lease = try_acquire().expect("native taskbar");
    assert!(query_xaml_start(lease), "UIA query did not recognize Start");
    assert!(
        xaml_start_present(&lease),
        "bounded query did not recognize Start"
    );
    let content = primary_content(&lease, 0).expect("primary tray");
    assert!(
        content_is_ready_for_replacement(content),
        "content mask: {content}"
    );
}

#[test]
fn visible_tray_does_not_verify_missing_recorded_content() {
    let expected = START_CONTENT | TASK_LIST_CONTENT | TASK_BAND_CONTENT;
    assert!(!content_is_restored(expected, Some(START_CONTENT)));
    assert!(!content_is_restored(expected, Some(TASK_LIST_CONTENT)));
    assert!(!content_is_restored(0, None));
    assert!(content_is_restored(expected, Some(expected)));
    assert!(!content_is_restored(0, Some(0)));
    assert!(!content_is_restored(0, Some(START_CONTENT)));
    assert!(!content_is_restored(START_CONTENT, Some(START_CONTENT)));
    assert!(content_is_restored(
        0,
        Some(START_CONTENT | TASK_BAND_CONTENT)
    ));
    assert!(!content_is_restored(
        XAML_START_CONTENT | TASK_BAND_CONTENT,
        Some(TASK_BAND_CONTENT)
    ));
    assert!(content_is_restored(
        XAML_START_CONTENT | TASK_BAND_CONTENT,
        Some(XAML_START_CONTENT | TASK_BAND_CONTENT)
    ));
}

#[test]
fn restored_start_can_change_its_shell_representation() {
    assert!(content_is_restored(
        START_CONTENT | TASK_BAND_CONTENT,
        Some(XAML_START_CONTENT | TASK_BAND_CONTENT)
    ));
    assert!(content_is_restored(
        XAML_START_CONTENT | TASK_BAND_CONTENT,
        Some(START_CONTENT | TASK_BAND_CONTENT)
    ));
    assert!(!content_is_restored(
        START_CONTENT | TASK_BAND_CONTENT,
        Some(XAML_START_CONTENT | TASK_LIST_CONTENT)
    ));
}

#[test]
fn replacement_requires_start_and_task_content() {
    assert!(!content_is_ready_for_replacement(0));
    assert!(!content_is_ready_for_replacement(START_CONTENT));
    assert!(!content_is_ready_for_replacement(
        TASK_LIST_CONTENT | TASK_BAND_CONTENT
    ));
    assert!(content_is_ready_for_replacement(
        START_CONTENT | TASK_LIST_CONTENT
    ));
    assert!(content_is_ready_for_replacement(
        START_CONTENT | TASK_BAND_CONTENT
    ));
    assert!(!content_is_ready_for_replacement(XAML_START_CONTENT));
    assert!(content_is_ready_for_replacement(
        XAML_START_CONTENT | TASK_BAND_CONTENT
    ));
}

#[test]
fn lease_rejects_our_own_process_and_null_handles() {
    let ours = TaskbarLease {
        hwnd: 1,
        pid: std::process::id(),
    };
    assert!(!ours.is_valid());
    let null = TaskbarLease { hwnd: 0, pid: 4 };
    assert!(!null.is_valid());
}

#[test]
fn tray_class_identity_rejects_recycled_windows() {
    // A recycled HWND inherits nothing from the destroyed tray: liveness and
    // PID checks alone would pass for another Explorer window of the same
    // process, so the class must match a real tray class (case-insensitive).
    assert!(is_tray_class("Shell_TrayWnd"));
    assert!(is_tray_class("shell_traywnd"));
    assert!(is_tray_class("Shell_SecondaryTrayWnd"));
    assert!(!is_tray_class("Progman"));
    assert!(!is_tray_class("Shell_TrayWnd2"));
    assert!(!is_tray_class(""));
    // A bogus lease never validates as the primary tray either.
    let bogus = TaskbarLease {
        hwnd: 0xDEAD,
        pid: 999_999,
    };
    assert!(!bogus.is_valid_primary());
}

#[test]
fn only_the_shell_process_owns_the_taskbar() {
    assert!(is_shell_owned(2564, 2564));
    // A fake tray in a test or a second dock process is not the taskbar.
    assert!(!is_shell_owned(3188, 2564));
    // No shell running: nothing qualifies.
    assert!(!is_shell_owned(2564, 0));
    assert!(!is_shell_owned(0, 0));
}
