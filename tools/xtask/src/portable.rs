//! Portable EXE gate: PE/COFF architecture, self-contained payload and the
//! short-lived icon-worker smoke test (formerly `scripts/check-portable.ps1`).

use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use crate::repo_path;

const MACHINE_X86: u16 = 0x014C;
const MACHINE_X64: u16 = 0x8664;
const SMOKE_TIMEOUT: Duration = Duration::from_secs(20);

fn infer_architecture(name: &str) -> Option<&'static str> {
    let lower = name.to_ascii_lowercase();
    if lower.contains("x86") {
        Some("x86")
    } else if lower.contains("x64") {
        Some("x64")
    } else {
        None
    }
}

fn pe_machine(path: &Path) -> Result<u16, String> {
    let bytes =
        fs::read(path).map_err(|error| format!("Cannot read {}: {error}", path.display()))?;
    if bytes.len() < 64 || bytes[0] != b'M' || bytes[1] != b'Z' {
        return Err(format!(
            "Not a valid Windows executable: {}",
            path.display()
        ));
    }
    let header = bytes
        .get(0x3C..0x40)
        .ok_or_else(|| format!("Missing PE offset in {}", path.display()))?;
    let offset = u32::from_le_bytes(header.try_into().expect("4-byte slice")) as usize;
    let signature = bytes
        .get(offset..offset + 4)
        .ok_or_else(|| format!("Truncated PE header in {}", path.display()))?;
    if signature != b"PE\0\0" {
        return Err(format!("Missing PE signature: {}", path.display()));
    }
    let machine = bytes
        .get(offset + 4..offset + 6)
        .ok_or_else(|| format!("Truncated COFF header in {}", path.display()))?;
    Ok(u16::from_le_bytes(
        machine.try_into().expect("2-byte slice"),
    ))
}

fn sidecar_dlls(directory: &Path) -> Result<Vec<String>, String> {
    let entries = fs::read_dir(directory)
        .map_err(|error| format!("Cannot list {}: {error}", directory.display()))?;
    let mut names = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|error| format!("Cannot read directory entry: {error}"))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let lower = name.to_ascii_lowercase();
        if std::path::Path::new(&lower)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("dll"))
            && !lower.starts_with("api-ms-win-")
        {
            names.push(name);
        }
    }
    names.sort();
    Ok(names)
}

fn smoke_test(exe: &Path) -> Result<(), String> {
    let mut child = Command::new(exe)
        .arg("--extract-icons")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| format!("Cannot start {}: {error}", exe.display()))?;
    // The icon worker exits as soon as stdin is closed; never opens the dock.
    drop(child.stdin.take());
    let deadline = Instant::now() + SMOKE_TIMEOUT;
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(status)) => {
                return Err(format!(
                    "Icon-worker smoke test failed with status {status}"
                ));
            }
            Ok(None) if Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(50));
            }
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(
                    "Rust EXE did not exit from icon-worker mode within 20 seconds.".to_owned(),
                );
            }
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("Could not wait for the icon worker: {error}"));
            }
        }
    }
}

fn verify_sibling_settings_pe(
    directory: &Path,
    architecture: &str,
    expected: u16,
) -> Result<String, String> {
    let candidates = [
        format!("OpenTaskbarSettings-{architecture}.exe"),
        "OpenTaskBarSettings.exe".to_owned(),
    ];
    let mut verified_name: Option<String> = None;
    for settings_name in &candidates {
        let settings_exe = directory.join(settings_name);
        if settings_exe.is_file() {
            let settings_machine = pe_machine(&settings_exe)?;
            if settings_machine != expected {
                return Err(format!(
                    "Wrong PE machine for {settings_name}: 0x{settings_machine:04X}, expected 0x{expected:04X} ({architecture})."
                ));
            }
            if verified_name.is_none() {
                verified_name = Some(settings_name.clone());
            }
        }
    }
    verified_name.ok_or_else(|| {
        format!(
            "Companion Settings executable is missing next to the portable dock EXE in {} (expected {} or {}).",
            directory.display(),
            candidates[0],
            candidates[1],
        )
    })
}

pub fn run(
    output_dir: Option<String>,
    executable_name: Option<String>,
    architecture: Option<String>,
) -> Result<String, Vec<String>> {
    let directory = output_dir.map_or_else(
        || crate::repo_root().join("artifacts/release"),
        |value| repo_path(&value),
    );
    let name = executable_name.unwrap_or_else(|| "OpenTaskbar-x64.exe".to_owned());
    let architecture = architecture
        .or_else(|| infer_architecture(&name).map(str::to_owned))
        .ok_or_else(|| {
            vec![format!(
                "Cannot infer architecture from {name}; pass --architecture."
            )]
        })?;
    let expected = match architecture.as_str() {
        "x86" => MACHINE_X86,
        "x64" => MACHINE_X64,
        _ => {
            return Err(vec![format!(
                "Unsupported architecture {architecture}; expected x64 or x86."
            )]);
        }
    };

    let exe = directory.join(&name);
    if !exe.is_file() {
        return Err(vec![format!(
            "Rust portable executable is missing: {}",
            exe.display()
        )]);
    }
    let machine = match pe_machine(&exe) {
        Ok(machine) => machine,
        Err(error) => return Err(vec![error]),
    };
    if machine != expected {
        return Err(vec![format!(
            "Wrong PE machine for {name}: 0x{machine:04X}, expected 0x{expected:04X} ({architecture})."
        )]);
    }
    let settings_name = match verify_sibling_settings_pe(&directory, &architecture, expected) {
        Ok(settings_name) => settings_name,
        Err(error) => return Err(vec![error]),
    };
    let sidecars = match sidecar_dlls(&directory) {
        Ok(names) => names,
        Err(error) => return Err(vec![error]),
    };
    if !sidecars.is_empty() {
        return Err(vec![format!(
            "Unexpected sidecar DLLs next to the Rust EXE: {}",
            sidecars.join(", ")
        )]);
    }
    if let Err(error) = smoke_test(&exe) {
        return Err(vec![error]);
    }
    Ok(format!(
        "Portable EXE OK: {name} + {settings_name} PE machine 0x{machine:04X} ({architecture}), no sidecar DLLs, icon-worker smoke test passed."
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(label: &str) -> Self {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "ot-xtask-portable-{label}-{}-{nanos}",
                std::process::id()
            ));
            fs::create_dir_all(&path).expect("create temp dir");
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn minimal_pe(machine: u16) -> Vec<u8> {
        let mut bytes = vec![0u8; 0x48];
        bytes[0..2].copy_from_slice(b"MZ");
        bytes[0x3C..0x40].copy_from_slice(&0x40u32.to_le_bytes());
        bytes[0x40..0x44].copy_from_slice(b"PE\0\0");
        bytes[0x44..0x46].copy_from_slice(&machine.to_le_bytes());
        bytes
    }

    #[test]
    fn architecture_is_inferred_from_the_asset_name() {
        assert_eq!(infer_architecture("OpenTaskbar-x64.exe"), Some("x64"));
        assert_eq!(infer_architecture("OpenTaskbar-x86.exe"), Some("x86"));
        assert_eq!(infer_architecture("OpenTaskbar.exe"), None);
    }

    #[test]
    fn sibling_settings_pe_check_rejects_missing_and_mismatched_binaries() {
        let missing_dir = TempDir::new("missing");
        let missing_err = verify_sibling_settings_pe(&missing_dir.0, "x64", MACHINE_X64)
            .expect_err("missing sibling Settings binary must fail");
        assert!(missing_err.contains("OpenTaskbarSettings-x64.exe"));
        assert!(missing_err.contains("OpenTaskBarSettings.exe"));

        // `run` must also fail before the smoke test when only the dock EXE is present.
        fs::write(
            missing_dir.0.join("OpenTaskbar-x64.exe"),
            minimal_pe(MACHINE_X64),
        )
        .expect("write dock pe");
        let run_err = run(
            Some(missing_dir.0.to_string_lossy().into_owned()),
            Some("OpenTaskbar-x64.exe".to_owned()),
            Some("x64".to_owned()),
        )
        .expect_err("portable gate must reject missing Settings binary");
        assert!(
            run_err
                .iter()
                .any(|msg| msg.contains("Companion Settings executable is missing"))
        );

        let arch_dir = TempDir::new("arch");
        fs::write(
            arch_dir.0.join("OpenTaskbarSettings-x64.exe"),
            minimal_pe(MACHINE_X64),
        )
        .expect("write x64 settings pe");
        assert_eq!(
            verify_sibling_settings_pe(&arch_dir.0, "x64", MACHINE_X64).as_deref(),
            Ok("OpenTaskbarSettings-x64.exe")
        );

        let standard_dir = TempDir::new("standard");
        fs::write(
            standard_dir.0.join("OpenTaskBarSettings.exe"),
            minimal_pe(MACHINE_X86),
        )
        .expect("write x86 settings pe");
        assert_eq!(
            verify_sibling_settings_pe(&standard_dir.0, "x86", MACHINE_X86).as_deref(),
            Ok("OpenTaskBarSettings.exe")
        );

        let wrong_arch_err = verify_sibling_settings_pe(&standard_dir.0, "x64", MACHINE_X64)
            .expect_err("wrong architecture Settings binary must fail");
        assert!(wrong_arch_err.contains("Wrong PE machine"));
    }
}
