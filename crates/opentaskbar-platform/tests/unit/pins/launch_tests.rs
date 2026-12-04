use super::*;

#[test]
fn steam_helper_prefers_the_launcher_shortcut_without_special_arguments() {
    let helper = Path::new(r"C:\Apps\Steam\bin\cef\steamwebhelper.exe");
    let launcher = Path::new(r"C:\Apps\Steam\steam.exe");
    let ancestors: Vec<_> = helper.ancestors().skip(1).take(4).collect();
    assert!(is_helper(helper));
    assert_eq!(
        shortcut_rank(launcher, &ancestors, Some(launcher), false),
        Some((0, false))
    );
    assert_eq!(
        shortcut_rank(launcher, &ancestors, Some(launcher), true),
        Some((0, true))
    );
    assert_eq!(
        shortcut_rank(helper, &ancestors, Some(launcher), false),
        None
    );
    assert!(shortcut_rank(launcher, &ancestors, None, false).is_some());
    assert_eq!(
        shortcut_rank(
            Path::new(r"C:\Apps\Other\Other.exe"),
            &ancestors,
            None,
            false
        ),
        None
    );
}

#[test]
fn modern_helper_process_names_are_detected_without_matching_normal_apps() {
    for name in [
        "crashpad_handler.exe",
        "CrashpadHandler.exe",
        "chrome_crashpad_handler.exe",
        "gpu-process.exe",
        "gpu_process.exe",
        "utility.exe",
        "renderer.exe",
        "zygote.exe",
        "steamwebhelper.exe",
        "webhelper.exe",
        "cef103.exe",
        "cef.dll.exe",
        "CefSharp.BrowserSubprocess.exe",
    ] {
        assert!(is_helper_name(name), "{name} must be treated as a helper");
    }
    for name in [
        "steam.exe",
        "explorer.exe",
        "notepad.exe",
        "HelpSelector.exe",
        "Cefalo.exe",
        "MyUtility Billing.exe",
        "GPU Dashboard.exe",
    ] {
        assert!(!is_helper_name(name), "{name} must stay a normal app");
    }

    // A generic `bin` directory alone is not a helper marker.
    assert!(!is_helper(Path::new(r"C:\Apps\MyApp\bin\MyApp.exe")));
    assert!(is_helper(Path::new(
        r"C:\Apps\Steam\bin\cef\steamwebhelper.exe"
    )));
    assert!(is_helper(Path::new(
        r"C:\Apps\Chrome\Application\crashpad_handler.exe"
    )));
}

#[test]
fn an_unresolved_helper_is_refused_instead_of_launched() {
    let helper = Path::new(r"C:\Apps\Unknown\crashpad_handler.exe");
    let refusal =
        helper_launch_result(helper, None).expect_err("unresolved helper must be refused");
    assert!(refusal.contains("Refusing to launch unresolved helper"));
    let launcher = Path::new(r"C:\Apps\Unknown\Unknown.exe");
    assert_eq!(
        helper_launch_result(helper, Some(launcher.to_path_buf())).expect("mapped launcher"),
        launcher.to_string_lossy()
    );
    // The launch path must route helpers through the refusal decision and
    // never hand an empty/unresolved target to ShellExecuteExW.
    let src = include_str!("../../../src/pins/launch.rs");
    let prod = src.split("#[cfg(test)]").next().unwrap_or(src);
    assert!(prod.contains("helper_launch_result(Path::new(exe), resolve_helper_target"));
    assert!(prod.contains("target.trim().is_empty()"));
}

#[test]
fn dock_launch_preserves_internet_shortcuts_and_normalizes_store_targets() {
    let internet_shortcut = r"C:\Shortcuts\Steam game.url";
    assert_eq!(
        resolve_app_target(internet_shortcut.to_owned(), None),
        internet_shortcut
    );
    assert_eq!(
        resolve_app_target(
            r"  shell:appsfolder\Example.Product_0123456789abc!Client  ".to_owned(),
            None
        ),
        r"shell:AppsFolder\Example.Product_0123456789abc!Client"
    );
    assert_eq!(
        resolve_app_target(
            r"::{4234d49b-0245-4df3-b780-3893943456e1}\Microsoft.Windows.Explorer".to_owned(),
            None
        ),
        r"shell:AppsFolder\Microsoft.Windows.Explorer"
    );
    assert_eq!(
            resolve_app_target(
                r"shell:AppsFolder\windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel".to_owned(),
                None
            ),
            r"shell:AppsFolder\windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel"
        );
}
