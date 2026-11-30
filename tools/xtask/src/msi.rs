//! MSI installer gate: WiX ICE validation, dialog/payload contract and an
//! optional silent install into a custom folder (formerly
//! `scripts/check-rust-msi.ps1`).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::repo_path;

struct TempDir(PathBuf);

impl TempDir {
    fn new(prefix: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("{prefix}-{}-{nanos}", std::process::id()));
        if let Err(error) = fs::create_dir_all(&path) {
            eprintln!("warning: could not create {}: {error}", path.display());
        }
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn find_wix(root: &Path, explicit: Option<String>, version: &str) -> Result<PathBuf, String> {
    if let Some(value) = explicit {
        let path = PathBuf::from(value);
        if path.is_file() {
            return Ok(path);
        }
        return Err(format!("WiX tool is missing: {}", path.display()));
    }
    let local = root.join(format!("artifacts/tools/wix-{version}/wix.exe"));
    if local.is_file() {
        return Ok(local);
    }
    if Command::new("wix.exe")
        .arg("--version")
        .output()
        .is_ok_and(|output| output.status.success())
    {
        return Ok(PathBuf::from("wix.exe"));
    }
    let global = std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .unwrap_or_default()
        .join(".dotnet/tools/wix.exe");
    if global.is_file() {
        return Ok(global);
    }
    Err(format!(
        "WiX v{version} is required to verify the MSI (run cargo xtask release msi --tag TAG --install-tool first)."
    ))
}

fn run_checked(program: &Path, args: &[String], what: &str) -> Result<(), String> {
    let output = Command::new(program)
        .args(args)
        .output()
        .map_err(|error| format!("Cannot run {what}: {error}"))?;
    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let details = if stderr.trim().is_empty() {
        stdout.trim().to_owned()
    } else {
        stderr.trim().to_owned()
    };
    Err(format!("{what} failed ({}): {details}", output.status))
}

fn run_smoke_install(
    msi: &Path,
    install_dir: &Path,
    transform: Option<&Path>,
) -> Result<(), String> {
    if install_dir.exists() {
        fs::remove_dir_all(install_dir)
            .map_err(|error| format!("Cannot clean {}: {error}", install_dir.display()))?;
    }
    fs::create_dir_all(install_dir)
        .map_err(|error| format!("Cannot create {}: {error}", install_dir.display()))?;
    // Windows Installer rejects a directory property containing ".." segments.
    let canonical = install_dir
        .canonicalize()
        .map_err(|error| format!("Cannot resolve {}: {error}", install_dir.display()))?;
    let transform_arg = transform.map(|path| format!("TRANSFORMS=\"{}\"", path.display()));
    let msi_text = msi.to_string_lossy();
    let folder_arg = format!("INSTALLFOLDER=\"{}\"", canonical.display());

    let mut install_args = vec!["/i".to_owned(), format!("\"{msi_text}\"")];
    if let Some(arg) = &transform_arg {
        install_args.push(arg.clone());
    }
    install_args.extend(["/qn".to_owned(), "/norestart".to_owned(), folder_arg]);
    let install = Command::new("msiexec.exe")
        .args(&install_args)
        .status()
        .map_err(|error| format!("Cannot run msiexec install: {error}"))?;
    if !install.success() {
        return Err(format!("Silent MSI install failed with status {install}."));
    }
    if !install_dir.join("OpenTaskbar.exe").is_file() {
        return Err(format!(
            "MSI did not install OpenTaskbar.exe into the custom folder {}.",
            install_dir.display()
        ));
    }

    let mut uninstall_args = vec!["/x".to_owned(), format!("\"{msi_text}\"")];
    if let Some(arg) = &transform_arg {
        uninstall_args.push(arg.clone());
    }
    uninstall_args.extend(["/qn".to_owned(), "/norestart".to_owned()]);
    let uninstall = Command::new("msiexec.exe")
        .args(&uninstall_args)
        .status()
        .map_err(|error| format!("Cannot run msiexec uninstall: {error}"))?;
    if !uninstall.success() {
        return Err(format!(
            "Silent MSI uninstall failed with status {uninstall}."
        ));
    }
    if install_dir.exists() {
        return Err(format!(
            "MSI left the custom install folder behind after uninstall: {}",
            install_dir.display()
        ));
    }
    Ok(())
}

pub fn run(
    msi_path: Option<String>,
    architecture: Option<String>,
    wix_path: Option<String>,
    wix_version: Option<String>,
    transform: Option<String>,
    smoke_install: bool,
) -> Result<String, Vec<String>> {
    let Some(value) = msi_path else {
        return Err(vec!["Missing --msi-path PATH.".to_owned()]);
    };
    let msi = repo_path(&value);
    if !msi.is_file() {
        return Err(vec![format!("MSI package is missing: {}", msi.display())]);
    }
    let architecture = architecture.unwrap_or_else(|| "x64".to_owned());
    if !matches!(architecture.as_str(), "x64" | "x86") {
        return Err(vec![format!(
            "Unsupported architecture {architecture}; expected x64 or x86."
        )]);
    }
    let wix_version = wix_version.unwrap_or_else(|| "5.0.2".to_owned());
    let root = crate::repo_root();
    let wix = match find_wix(&root, wix_path, &wix_version) {
        Ok(wix) => wix,
        Err(error) => return Err(vec![error]),
    };

    // ICE91 warns about per-user folders in dual-purpose packages and ICE61
    // about same-version upgrades; both are intentional here.
    let msi_text = msi.to_string_lossy();
    let validate_args = vec![
        "msi".to_owned(),
        "validate".to_owned(),
        msi_text.into_owned(),
        "-sice".to_owned(),
        "61".to_owned(),
        "-sice".to_owned(),
        "91".to_owned(),
    ];
    if let Err(error) = run_checked(&wix, &validate_args, "MSI ICE validation") {
        return Err(vec![error]);
    }

    let work = TempDir::new("opentaskbar-msi-check");
    let decompiled = work.0.join("package.wxs");
    let intermediate = work.0.join("intermediate");
    let msi_text = msi.to_string_lossy();
    let decompile_args = vec![
        "msi".to_owned(),
        "decompile".to_owned(),
        msi_text.into_owned(),
        "-out".to_owned(),
        decompiled.to_string_lossy().into_owned(),
        "-intermediateFolder".to_owned(),
        intermediate.to_string_lossy().into_owned(),
    ];
    if let Err(error) = run_checked(&wix, &decompile_args, "MSI decompile") {
        return Err(vec![error]);
    }
    let source = match fs::read_to_string(&decompiled) {
        Ok(source) => source,
        Err(error) => {
            return Err(vec![format!(
                "Cannot read decompiled MSI {}: {error}",
                decompiled.display()
            )]);
        }
    };
    let required = [
        ("InstallDirDlg", "Destination Folder dialog"),
        ("WIXUI_INSTALLDIR", "install directory property"),
        ("Scope=\"perUser\"", "per-user install scope"),
        ("Name=\"OpenTaskbar.exe\"", "OpenTaskbar.exe payload"),
    ];
    let product_name = format!("Name=\"OpenTaskbar ({architecture})\"");
    let missing: Vec<&str> = required
        .iter()
        .filter(|(token, _)| !source.contains(token))
        .map(|(_, meaning)| *meaning)
        .chain((!source.contains(&product_name)).then_some("x64/x86 product name as a fallback"))
        .collect();
    if !missing.is_empty() {
        return Err(vec![format!(
            "MSI {} is missing: {}.",
            msi.display(),
            missing.join(", ")
        )]);
    }

    if smoke_install {
        let transform_path = transform.map(|value| repo_path(&value));
        if let Some(path) = &transform_path
            && !path.is_file()
        {
            return Err(vec![format!(
                "Language transform is missing: {}",
                path.display()
            )]);
        }
        let install_dir = root.join(format!("artifacts/tmp/msi-smoke-{architecture}"));
        if let Err(error) = run_smoke_install(&msi, &install_dir, transform_path.as_deref()) {
            return Err(vec![error]);
        }
    }

    let mut message = format!(
        "MSI check passed for {}: ICE validation, Destination Folder dialog, per-user scope and {} payload present.",
        msi.file_name().unwrap_or_default().to_string_lossy(),
        architecture
    );
    if smoke_install {
        message.push_str(" Silent custom-folder install/uninstall passed.");
    }
    Ok(message)
}
