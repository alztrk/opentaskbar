use super::*;

#[test]
fn tray_flyout_options_arm_external_native_menu_retention() {
    use crate::ui::flyout::FlyoutOptions;
    let default = FlyoutOptions::default();
    let tray = FlyoutOptions::tray();
    assert!(!default.retain_for_external_context_menu);
    assert!(tray.retain_for_external_context_menu);
    assert!(!tray.stays_open);
}

#[test]
fn version_name_prefers_description_then_product() {
    assert_eq!(
        select_version_name(|k| Some(k.to_owned())).as_deref(),
        Some("FileDescription")
    );
    assert_eq!(
        select_version_name(|k| Some(
            if k == "FileDescription" {
                " "
            } else {
                "VMware Tools"
            }
            .to_owned()
        ))
        .as_deref(),
        Some("VMware Tools")
    );
}

#[test]
fn missing_version_name_uses_capitalized_stem() {
    assert_eq!(select_version_name(|_| None), None);
    assert_eq!(friendly_name(r"Z:\missing\vmtoolsd.exe"), "Vmtoolsd");
    // Cached per path (case-insensitively) without changing the answer.
    assert_eq!(friendly_name(r"Z:\MISSING\VMTOOLSD.EXE"), "Vmtoolsd");
    assert_eq!(stem_name(""), "App");
}

fn icon(path: &str, name: &str, guid: Option<&str>) -> TrayIconInfo {
    TrayIconInfo {
        key: tray_host::pin_key(guid, Some(path), None),
        name: name.to_owned(),
        executable_path: path.to_owned(),
        guid: guid.map(str::to_owned),
        uid: None,
        is_promoted: false,
    }
}

fn window(path: &str, pid: u32, hwnd: usize) -> RunningWindow {
    RunningWindow {
        hwnd,
        pid,
        title: "Visible Window".to_owned(),
        exe_path: path.to_owned(),
        aumid: String::new(),
        is_foreground: false,
    }
}

#[test]
fn registry_icons_are_listed_even_when_the_app_has_a_visible_window() {
    let apps = merge_background_apps(
        vec![icon(r"C:\Apps\Tray.exe", "Tray App", None)],
        vec![window(r"C:\Apps\Tray.EXE", 4242, 99)],
    );
    assert_eq!(apps.len(), 1, "a visible window must not suppress the icon");
    assert_eq!(apps[0].name, "Tray App");
    assert_eq!(apps[0].exe_path, r"C:\Apps\Tray.exe");
    assert_eq!((apps[0].pid, apps[0].hwnd), (4242, 99));
}

#[test]
fn registry_icon_does_not_borrow_window_from_different_executable_path() {
    let apps = merge_background_apps(
        vec![icon(r"C:\Old\Tray.exe", "Tray", None)],
        vec![window(r"C:\New\Tray.exe", 4242, 99)],
    );
    assert_eq!((apps[0].pid, apps[0].hwnd), (0, 0));
}

#[test]
fn registry_icon_without_a_live_process_is_still_pinnable() {
    let apps = merge_background_apps(
        vec![icon(r"C:\Apps\Tray.exe", "Tray", Some("guid-key"))],
        vec![],
    );
    assert_eq!(apps.len(), 1);
    assert_eq!(apps[0].pid, 0);
    assert_eq!(apps[0].hwnd, 0);
    assert!(apps[0].key.is_some());
}

#[test]
fn window_fallback_skips_helper_executables() {
    let apps = merge_background_apps(
        vec![],
        vec![
            window(r"C:\Windows\System32\rundll32.exe", 1, 10),
            window(r"C:\Apps\Real.exe", 2, 20),
        ],
    );
    assert_eq!(apps.len(), 1);
    assert_eq!(apps[0].exe_path, r"C:\Apps\Real.exe");
    assert_eq!(apps[0].hwnd, 20);
}

#[test]
fn app_row_ids_follow_the_four_action_stride() {
    // open | pin | stop | close - contiguous ids per row, never overlapping.
    for i in 0..8u32 {
        let base = APP_ROW_ID_BASE + i * APP_ROW_ID_STRIDE;
        assert_eq!(
            app_row_ids(base),
            (base, base + 1, base + 2, base + 3),
            "row {i} must allocate four distinct action ids"
        );
        if i > 0 {
            let prev = app_row_ids(base - APP_ROW_ID_STRIDE).3;
            assert!(prev < app_row_ids(base).0, "rows must not share ids");
        }
    }
    // Footer ButtonBar ids (1, 2) and native-menu ids (>= 5000) are outside the row range.
    const {
        assert!(APP_ROW_ID_BASE > 2);
        assert!(NATIVE_MENU_COMMAND_BASE > APP_ROW_ID_BASE + APP_ROW_ID_STRIDE * 100);
    }
}

#[test]
fn app_row_id_decoding_recovers_row_and_action_without_collisions() {
    for i in 0..8usize {
        let base = APP_ROW_ID_BASE + i as u32 * APP_ROW_ID_STRIDE;
        let (open, pin, stop, close) = app_row_ids(base);
        assert_eq!(decode_app_row_id(open), Some((i, APP_ROW_OPEN_OFFSET)));
        assert_eq!(decode_app_row_id(pin), Some((i, APP_ROW_PIN_OFFSET)));
        assert_eq!(decode_app_row_id(stop), Some((i, APP_ROW_STOP_OFFSET)));
        assert_eq!(decode_app_row_id(close), Some((i, APP_ROW_CLOSE_OFFSET)));
    }
    // Ids below the row base (footer) and the native-menu remap are not row ids.
    assert_eq!(decode_app_row_id(0), None);
    assert_eq!(decode_app_row_id(1), None);
    assert_eq!(decode_app_row_id(2), None);
    assert_eq!(decode_app_row_id(99), None);
    // Native command ids are deliberately not special-cased by the pure decoder;
    // the context-menu handler resolves them separately from the native map.
    assert_eq!(
        decode_app_row_id(NATIVE_MENU_COMMAND_BASE),
        Some((
            ((NATIVE_MENU_COMMAND_BASE - APP_ROW_ID_BASE) / APP_ROW_ID_STRIDE) as usize,
            0
        ))
    );
}

#[test]
fn hwnd_fallback_selects_a_window_owned_by_the_icon_process() {
    let windows = vec![
        window(r"C:\Apps\Helper.exe", 77, 11),
        window(r"C:\Apps\Tray.exe", 4242, 99),
    ];
    assert_eq!(hwnd_for_pid(&windows, 4242), 99);
    assert_eq!(hwnd_for_pid(&windows, 77), 11);
    assert_eq!(hwnd_for_pid(&windows, 0), 0, "a missing pid has no window");
    assert_eq!(
        hwnd_for_pid(&windows, 9999),
        0,
        "an unrelated process must not lend its HWND"
    );
    let zero_hwnd = window(r"C:\Apps\Tray.exe", 5, 0);
    assert_eq!(hwnd_for_pid(&[zero_hwnd], 5), 0);
}

#[test]
fn hwnd_fallback_fills_only_rows_without_a_window() {
    let mut apps = vec![
        BackgroundApp {
            name: "Already matched".into(),
            exe_path: r"C:\Apps\One.exe".into(),
            hwnd: 10,
            pid: 1,
            key: None,
        },
        BackgroundApp {
            name: "Tray only".into(),
            exe_path: r"C:\Apps\Two.exe".into(),
            hwnd: 0,
            pid: 2,
            key: None,
        },
        BackgroundApp {
            name: "No process".into(),
            exe_path: r"C:\Apps\Three.exe".into(),
            hwnd: 0,
            pid: 0,
            key: None,
        },
    ];
    let windows = vec![
        window(r"C:\Apps\Unrelated.exe", 9, 33),
        window(r"C:\Apps\Two.exe", 2, 77),
    ];
    apply_hwnd_fallback(&mut apps, &windows, &[0, 88, 0]);
    assert_eq!(apps[0].hwnd, 10, "an existing hwnd must not be replaced");
    assert_eq!(apps[1].hwnd, 88, "find_app_window result wins");
    assert_eq!(apps[2].hwnd, 0, "a row without a pid stays unactionable");

    let mut fresh = vec![BackgroundApp {
        name: "Tray only".into(),
        exe_path: r"C:\Apps\Two.exe".into(),
        hwnd: 0,
        pid: 2,
        key: None,
    }];
    apply_hwnd_fallback(&mut fresh, &windows, &[0]);
    assert_eq!(
        fresh[0].hwnd, 77,
        "snapshot pid match is the second fallback"
    );
}

#[test]
fn native_menu_commands_are_remapped_without_colliding_with_rows() {
    let entries = vec![
        MenuEntry::item(1, MenuIcon::Terminal, "Restore".to_owned()),
        MenuEntry::Separator,
        MenuEntry::item(0xF020, MenuIcon::Close, "Minimize".to_owned()),
    ];
    let (commands, items) = remap_native_menu_entries(entries);
    assert_eq!(
        commands,
        vec![
            (NATIVE_MENU_COMMAND_BASE, 1),
            (NATIVE_MENU_COMMAND_BASE + 2, 0xF020),
        ]
    );
    assert!(matches!(items[1], MenuEntry::Separator));
    let MenuEntry::Item { id, .. } = items[0] else {
        panic!("first native entry must stay selectable");
    };
    assert_eq!(id, NATIVE_MENU_COMMAND_BASE);
    assert!(id >= 5000);
    // Native command ids must never collide with a widget row id (100..).
    assert!(
        items
            .iter()
            .all(|entry| !matches!(entry, MenuEntry::Item { id: 1..=99, .. }))
    );
}

#[test]
fn nested_native_menu_commands_are_remapped_and_dispatched() {
    let entries = vec![
        MenuEntry::item(4, MenuIcon::Terminal, "Top"),
        MenuEntry::submenu(
            MenuIcon::Terminal,
            "Nested",
            vec![
                MenuEntry::item(0xF020, MenuIcon::Close, "Minimize"),
                MenuEntry::submenu(
                    MenuIcon::Terminal,
                    "Deeper",
                    vec![MenuEntry::item(9, MenuIcon::Terminal, "Deep")],
                ),
            ],
        ),
    ];
    let (commands, items) = remap_native_menu_entries(entries);
    assert_eq!(
        commands,
        vec![
            (NATIVE_MENU_COMMAND_BASE, 4),
            (NATIVE_MENU_COMMAND_BASE + 2, 0xF020),
            (NATIVE_MENU_COMMAND_BASE + 4, 9),
        ]
    );
    let MenuEntry::Submenu { items: nested, .. } = &items[1] else {
        panic!("submenu must be preserved");
    };
    assert!(
        nested
            .iter()
            .all(|entry| !matches!(entry, MenuEntry::Item { id: 1..=99, .. }))
    );
    let MenuEntry::Submenu { items: deeper, .. } = &nested[1] else {
        panic!("nested submenu must be preserved");
    };
    assert!(matches!(deeper[0], MenuEntry::Item { id, .. } if id >= NATIVE_MENU_COMMAND_BASE));
}
