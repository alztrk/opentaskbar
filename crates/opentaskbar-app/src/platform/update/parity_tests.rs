// Legacy lint debt in this module; new code must satisfy the workspace lints.
#![allow(clippy::format_collect)]
use super::*;

#[test]
fn packaged_guard_accepts_insufficient_buffer() {
    assert!(status_means_packaged(ERROR_SUCCESS_I32));
    // A null-buffer length query succeeds with 122 for packaged processes.
    assert!(status_means_packaged(ERROR_INSUFFICIENT_BUFFER_I32));
    assert!(!status_means_packaged(APPMODEL_ERROR_NO_PACKAGE_I32));
    assert!(!status_means_packaged(5));
    assert_eq!(find_newer_with_packaged(true), Ok(None));
}

#[test]
fn digest_comparison_is_exact_and_constant_time() {
    let expected = [0xAAu8, 0xBB, 0xCC, 0xDD];
    assert!(constant_time_eq(&expected, &[0xAA, 0xBB, 0xCC, 0xDD]));
    assert!(!constant_time_eq(&expected, &[0xAA, 0xBB, 0xCC, 0xDE]));
    assert!(!constant_time_eq(&expected, &[0xAA, 0xBB, 0xCC]));
    assert!(!constant_time_eq(&expected, &[]));
}

#[test]
fn version_parsing_and_comparison() {
    assert_eq!(
        Version::parse("v1.2.3-beta.1"),
        Some(Version {
            major: 1,
            minor: 2,
            build: 3,
            revision: 0,
            channel: ReleaseChannel::Prerelease(1),
        })
    );
    assert_eq!(
        Version::parse("v0.3.5-dev"),
        Some(Version {
            major: 0,
            minor: 3,
            build: 5,
            revision: 0,
            channel: ReleaseChannel::Dev(0),
        })
    );
    assert_eq!(
        Version::parse("v0.3.5-stable"),
        Some(Version {
            major: 0,
            minor: 3,
            build: 5,
            revision: 0,
            channel: ReleaseChannel::Stable,
        })
    );
    assert_eq!(
        Version::parse("2.0"),
        Some(Version {
            major: 2,
            minor: 0,
            build: 0,
            revision: 0,
            channel: ReleaseChannel::Stable,
        })
    );
    assert_eq!(Version::parse("nope"), None);
    // Both comparators must agree that a five-component tag is invalid.
    assert_eq!(version_parts("1.2.3.4.5"), None);
    assert_eq!(Version::parse("1.2.3.4.5"), None);
    assert_eq!(version_parts("v1.3"), Some([1, 3, 0, 0]));
    assert!(Version::parse("1.3.0").unwrap() > Version::parse("1.2.9").unwrap());
}

#[test]
fn parses_release_and_selects_arch_asset() {
    let json = r#"{
            "tag_name":"v9.8.7","html_url":"https://example.com/release",
            "assets":[
                {"name":"OpenTaskbar.exe","browser_download_url":"https://e/legacy","size":1000},
                {"name":"OpenTaskbar-x64.exe","browser_download_url":"https://e/x64","size":2000000,"digest":"sha256:0000000000000000000000000000000000000000000000000000000000000000"}
            ]
        }"#;
    let release = parse_release_detailed(json, Version::current(), Some("x64")).unwrap();
    assert_eq!(release.download_url.as_deref(), Some("https://e/x64"));
    assert_eq!(
        release.version,
        Version {
            major: 9,
            minor: 8,
            build: 7,
            revision: 0,
            channel: ReleaseChannel::Stable,
        }
    );
    assert!(
        parse_release_detailed(
            json,
            Version {
                major: 99,
                ..Version::default()
            },
            None
        )
        .is_none()
    );
}

#[test]
fn batch_script_is_safe_and_bom_free() {
    assert!(escape_batch_value("C:\\a\"b").is_err());
    assert_eq!(escape_batch_value("C:\\100%.exe").unwrap(), "C:\\100%%.exe");
    let script = generate_updater_script(
        Path::new("C:\\temp\\new.exe"),
        Path::new("C:\\app\\OpenTaskbar.exe"),
    )
    .unwrap();
    assert!(script.starts_with("@echo off\r\n"));
    assert!(script.contains("set \"SRC=C:\\temp\\new.exe\""));
    assert!(script.contains("goto launch"));
    assert!(is_valid_sha256_digest(Some(
        "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
    )));
    assert!(!is_valid_sha256_digest(Some("md5:abc")));
}

#[test]
fn sha256_matches_known_vector() {
    let digest = sha256(b"abc");
    assert_eq!(
        digest
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>(),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}

#[test]
fn digest_validation_never_panics_on_multibyte_input() {
    // 71 bytes total, but byte 7 lands inside a 4-byte character: get(..7) must return None.
    let split_character = format!("😀{}", "a".repeat(67));
    assert!(!is_valid_sha256_digest(Some(&split_character)));
    assert!(!valid_digest(Some(&split_character)));
    // ASCII prefix, but the 64-byte tail is multi-byte UTF-8, not hex digits.
    let multibyte_tail = format!("sha256:{}", "ç".repeat(32));
    assert_eq!(multibyte_tail.len(), 71);
    assert!(!is_valid_sha256_digest(Some(&multibyte_tail)));
    assert!(!valid_digest(Some(&multibyte_tail)));
    assert!(is_valid_sha256_digest(Some(
        "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
    )));
}

#[test]
fn write_updater_script_handles_unicode_spaces_and_percent() {
    let dir = std::env::temp_dir().join(format!("opentaskbar-update-test-{}", std::process::id()));
    let _ = fs::create_dir_all(&dir);
    let script_path = dir.join("apply-update.cmd");
    let temp_exe =
        Path::new(r"C:\Users\agnes\AppData\Local\Temp\Yeni Güncelleme %1\OpenTaskbar.exe");
    let target_exe = Path::new(r"C:\Program Files\OpenTaskbar %D\OpenTaskbar.exe");
    write_updater_script(&script_path, temp_exe, target_exe).unwrap();
    let bytes = fs::read(&script_path).unwrap();
    let _ = fs::remove_file(&script_path);
    let _ = fs::remove_dir(&dir);
    assert!(
        !bytes.starts_with(&[0xEF, 0xBB, 0xBF]),
        "the .cmd file must not start with a UTF-8 BOM"
    );
    let text = String::from_utf8(bytes).unwrap();
    assert!(text.starts_with("@echo off\r\n"));
    assert!(text.contains("chcp 65001 >nul"));
    assert!(text.contains(
        r#"set "SRC=C:\Users\agnes\AppData\Local\Temp\Yeni Güncelleme %%1\OpenTaskbar.exe""#
    ));
    assert!(text.contains(r#"set "DST=C:\Program Files\OpenTaskbar %%D\OpenTaskbar.exe""#));
    assert!(text.contains("goto launch"));
}

#[cfg(windows)]
#[test]
fn embedded_updater_is_staged_exclusively_in_separate_directories() {
    assert!(UPDATER_BYTES.len() > 2048);
    assert_eq!(&UPDATER_BYTES[..2], b"MZ");
    let first = create_update_dir().unwrap();
    let second = create_update_dir().unwrap();
    assert_ne!(first, second);
    let helper = first.join("OpenTaskbarUpdater.exe");
    write_new_file(&helper, UPDATER_BYTES).unwrap();
    assert_eq!(
        write_new_file(&helper, b"replacement").unwrap_err().kind(),
        std::io::ErrorKind::AlreadyExists
    );
    assert_eq!(fs::read(&helper).unwrap(), UPDATER_BYTES);
    fs::remove_file(helper).unwrap();
    fs::remove_dir(first).unwrap();
    fs::remove_dir(second).unwrap();
}

#[test]
fn build_updater_args_formats_pids_paths_and_digest() {
    let args = build_updater_args(
        4200,
        Some(4300),
        Path::new(r"C:\Temp\new.exe"),
        Path::new(r"C:\App Dir\OpenTaskBar.exe"),
        "deadbeef",
    );
    assert_eq!(
        args,
        [
            "--pid=4200",
            "--settings-pid=4300",
            r"--src=C:\Temp\new.exe",
            r"--dst=C:\App Dir\OpenTaskBar.exe",
            "--sha256=deadbeef",
        ]
        .map(OsString::from)
    );
    // Duplicate PID (dock triggering its own update) omits --settings-pid.
    let same = build_updater_args(
        4200,
        Some(4200),
        Path::new(r"C:\Temp\new.exe"),
        Path::new(r"C:\App\OpenTaskBar.exe"),
        "deadbeef",
    );
    assert_eq!(same.len(), 4);
}

#[cfg(windows)]
#[test]
fn updater_parameters_preserve_unicode_spaced_paths() {
    let args = [
        OsString::from("--pid=4200"),
        OsString::from(r"--dst=C:\Gürev üubugu\OpenTaskBar.exe"),
    ];
    let encoded = updater_parameters(&args).unwrap();
    assert_eq!(encoded.last(), Some(&0));
    assert_eq!(
        String::from_utf16(&encoded[..encoded.len() - 1]).unwrap(),
        r#""--pid=4200" "--dst=C:\Gürev üubugu\OpenTaskBar.exe""#
    );
    assert!(updater_parameters(&[OsString::from("bad\"argument")]).is_none());
}

#[test]
fn target_dock_executable_resolves_sibling_when_called_from_settings_binary() {
    let dir = std::env::temp_dir().join(format!("ot-update-target-{}", std::process::id()));
    let _ = fs::create_dir_all(&dir);
    let dock = dir.join("OpenTaskBar.exe");
    let settings = dir.join("OpenTaskBarSettings.exe");
    fs::write(&dock, b"MZ").unwrap();
    fs::write(&settings, b"MZ").unwrap();

    assert_eq!(target_dock_executable(&settings), dock);
    assert_eq!(target_dock_executable(&dock), dock);
    assert_eq!(
        resolve_settings_update_target(&dock).as_deref(),
        Some(settings.as_path())
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn resolve_settings_update_target_self_heals_missing_settings_and_preserves_arch_sibling() {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let base = std::env::temp_dir().join(format!(
        "ot-update-self-heal-{}-{nanos}",
        std::process::id()
    ));

    // Legacy single-EXE install (e.g. upgrading from v0.3.4 without OpenTaskBarSettings.exe)
    // defaults to sibling OpenTaskBarSettings.exe so dual-binary ZIP updates self-heal it.
    let single_dir = base.join("single");
    fs::create_dir_all(&single_dir).unwrap();
    let legacy_dock = single_dir.join("OpenTaskbar-v0.3.4-stable-win-x64.exe");
    fs::write(&legacy_dock, b"MZ").unwrap();
    assert_eq!(
        resolve_settings_update_target(&legacy_dock).as_deref(),
        Some(single_dir.join("OpenTaskBarSettings.exe").as_path())
    );

    // Existing arch-suffixed Settings binary is preserved in place.
    let arch_dir = base.join("arch");
    fs::create_dir_all(&arch_dir).unwrap();
    let arch_dock = arch_dir.join("OpenTaskbar-x64.exe");
    let arch_settings = arch_dir.join("OpenTaskbarSettings-x64.exe");
    fs::write(&arch_dock, b"MZ").unwrap();
    fs::write(&arch_settings, b"MZ").unwrap();
    assert_eq!(
        resolve_settings_update_target(&arch_dock).as_deref(),
        Some(arch_settings.as_path())
    );
    assert_eq!(target_dock_executable(&arch_settings), arch_dock);

    // Bare executable path without a parent directory returns None.
    assert_eq!(
        resolve_settings_update_target(Path::new("OpenTaskBar.exe")),
        None
    );

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn resolve_updater_pids_handles_all_dock_and_settings_combinations() {
    // Settings triggered update while dock is running.
    assert_eq!(
        resolve_updater_pids(true, 4300, Some(4200), None),
        (4200, Some(4300))
    );
    // Settings triggered update while dock is NOT running: dock_pid=0, settings_pid=self.
    assert_eq!(
        resolve_updater_pids(true, 4300, None, None),
        (0, Some(4300))
    );
    // Settings triggered update when found_dock_pid erroneously matches self_pid: deduplicated to 0.
    assert_eq!(
        resolve_updater_pids(true, 4300, Some(4300), None),
        (0, Some(4300))
    );
    // Dock triggered update while Settings is open.
    assert_eq!(
        resolve_updater_pids(false, 4200, Some(4200), Some(4300)),
        (4200, Some(4300))
    );
    // Dock triggered update when FindWindowW didn't find a dock yet, with Settings open.
    assert_eq!(
        resolve_updater_pids(false, 4200, None, Some(4300)),
        (4200, Some(4300))
    );
    // Dock triggered update while Settings is closed.
    assert_eq!(
        resolve_updater_pids(false, 4200, Some(4200), None),
        (4200, None)
    );
    // Same-PID deduplication when dock reports its own PID as settings PID.
    assert_eq!(
        resolve_updater_pids(false, 4200, Some(4200), Some(4200)),
        (4200, None)
    );
    // Passing dock_pid=0 still emits --settings-pid when Settings runs without a dock.
    let settings_only_args = build_updater_args(
        0,
        Some(4300),
        Path::new(r"C:\Temp\new.exe"),
        Path::new(r"C:\App\OpenTaskBar.exe"),
        "deadbeef",
    );
    assert_eq!(
        settings_only_args,
        [
            "--pid=0",
            "--settings-pid=4300",
            r"--src=C:\Temp\new.exe",
            r"--dst=C:\App\OpenTaskBar.exe",
            "--sha256=deadbeef",
        ]
        .map(OsString::from)
    );
}

#[test]
fn build_updater_args_with_settings_includes_settings_payload_flags() {
    let args = build_updater_args_with_settings(
        4200,
        Some(4300),
        Path::new(r"C:\Temp\dock.exe"),
        Path::new(r"C:\App\OpenTaskBar.exe"),
        "aaaa",
        Some((
            Path::new(r"C:\Temp\settings.exe"),
            Path::new(r"C:\App\OpenTaskBarSettings.exe"),
            "bbbb",
        )),
    );
    assert_eq!(
        args,
        [
            "--pid=4200",
            "--settings-pid=4300",
            r"--src=C:\Temp\dock.exe",
            r"--dst=C:\App\OpenTaskBar.exe",
            "--sha256=aaaa",
            r"--settings-src=C:\Temp\settings.exe",
            r"--settings-dst=C:\App\OpenTaskBarSettings.exe",
            "--settings-sha256=bbbb",
        ]
        .map(OsString::from)
    );
}

#[test]
fn extract_archive_binaries_reads_single_and_dual_payloads_and_rejects_bad_zips() {
    use std::io::{Cursor, Write};
    use zip::write::SimpleFileOptions;

    let build_zip = |entries: &[(&str, &[u8])]| -> Vec<u8> {
        let mut buf = Vec::new();
        {
            let mut writer = zip::ZipWriter::new(Cursor::new(&mut buf));
            let opts = SimpleFileOptions::default();
            for (name, bytes) in entries {
                writer.start_file(*name, opts).unwrap();
                writer.write_all(bytes).unwrap();
            }
            writer.finish().unwrap();
        }
        buf
    };

    let valid = build_zip(&[
        ("OpenTaskBar.exe", b"MZdock-payload"),
        ("OpenTaskBarSettings.exe", b"MZsettings-payload"),
        ("README.md", b"docs"),
    ]);
    let (dock, settings) = extract_archive_binaries(&valid).expect("both binaries");
    assert_eq!(dock, b"MZdock-payload");
    assert_eq!(settings.as_deref(), Some(&b"MZsettings-payload"[..]));

    // Single-binary release ZIPs carry only the dock; the Settings payload is optional.
    let dock_only = build_zip(&[("OpenTaskBar.exe", b"MZdock-only")]);
    let (dock, settings) = extract_archive_binaries(&dock_only).expect("dock-only ZIP");
    assert_eq!(dock, b"MZdock-only");
    assert_eq!(settings, None);

    // The dock binary is required; a ZIP without it is invalid.
    let missing_dock = build_zip(&[("OpenTaskBarSettings.exe", b"MZsettings")]);
    assert!(extract_archive_binaries(&missing_dock).is_none());

    let bad_magic = build_zip(&[
        ("OpenTaskBar.exe", b"MZdock"),
        ("OpenTaskBarSettings.exe", b"NOPE"),
    ]);
    assert!(extract_archive_binaries(&bad_magic).is_none());
}
