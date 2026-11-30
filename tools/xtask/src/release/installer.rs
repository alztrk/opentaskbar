//! Unsigned MSI installer and language transforms using pinned WiX.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const WIX_VERSION: &str = "5.0.2";

fn wix_output(root: &Path, tool: &Path, args: &[&str]) -> Result<String, String> {
    let output = Command::new(tool)
        .args(args)
        .current_dir(root)
        .output()
        .map_err(|error| error.to_string())?;
    if !output.status.success() {
        return Err(format!(
            "WiX failed: {}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

pub(super) fn resolve_wix(root: &Path, install: bool) -> Result<PathBuf, String> {
    let directory = root.join(format!("artifacts/tools/wix-{WIX_VERSION}"));
    let local = directory.join("wix.exe");
    let global = std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .map(|home| home.join(".dotnet/tools/wix.exe"));
    let mut candidates = vec![local.clone(), PathBuf::from("wix.exe")];
    candidates.extend(global);
    let correct_version = |tool: &Path| {
        wix_output(root, tool, &["--version"])
            .is_ok_and(|version| version.trim().split('+').next() == Some(WIX_VERSION))
    };
    let tool = if let Some(tool) = candidates.into_iter().find(|tool| correct_version(tool)) {
        tool
    } else if install {
        let directory = directory.to_str().ok_or("invalid WiX directory")?;
        super::execute(
            root,
            Path::new("dotnet"),
            &[
                "tool",
                "install",
                "--tool-path",
                directory,
                "wix",
                "--version",
                WIX_VERSION,
            ],
        )?;
        if !correct_version(&local) {
            return Err("installed WiX version does not match".to_owned());
        }
        local
    } else {
        return Err(format!("WiX {WIX_VERSION} required; use --install-tool"));
    };
    let extensions = wix_output(root, &tool, &["extension", "list", "-g"])?;
    let installed = extensions.lines().any(|line| {
        let mut fields = line.split_whitespace();
        fields.next() == Some("WixToolset.UI.wixext") && fields.next() == Some(WIX_VERSION)
    });
    if !installed {
        if !install {
            return Err("WiX UI extension missing; use --install-tool".to_owned());
        }
        let extension = format!("WixToolset.UI.wixext/{WIX_VERSION}");
        super::execute(root, &tool, &["extension", "add", "-g", &extension])?;
    }
    Ok(tool)
}

fn license_rtf(text: &str) -> String {
    let escaped = text
        .replace('\\', "\\\\")
        .replace('{', "\\{")
        .replace('}', "\\}")
        .replace("\r\n", "\\par ")
        .replace('\n', "\\par ");
    format!("{{\\rtf1\\ansi\\deff0{{\\fonttbl{{\\f0 Calibri;}}}}\\f0\\fs20 {escaped}}}")
}

pub(super) fn cultures(root: &Path) -> Result<Vec<String>, String> {
    let mut names = Vec::new();
    for entry in fs::read_dir(root.join("crates/opentaskbar-core/locales"))
        .map_err(|error| error.to_string())?
    {
        let path = entry.map_err(|error| error.to_string())?.path();
        if path.extension().and_then(|value| value.to_str()) == Some("json") {
            let name = path
                .file_stem()
                .and_then(|value| value.to_str())
                .ok_or("invalid locale filename")?;
            names.push(name.to_owned());
        }
    }
    names.sort();
    if names.len() != 14 || !names.iter().any(|name| name == "en-US") {
        return Err("expected 14 locale catalogs including en-US".to_owned());
    }
    Ok(names)
}

pub(super) fn run(args: &[String]) -> Result<(), String> {
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        println!(
            "Usage: cargo xtask release msi [--tag TAG] [--arch x64|x86] [--install-tool] [--dry-run]"
        );
        return Ok(());
    }
    let mut tag = None;
    let mut install = false;
    let mut build_args = Vec::new();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--tag" => tag = Some(iter.next().ok_or("--tag requires a value")?.as_str()),
            "--install-tool" => install = true,
            "--arch" => {
                build_args.push(arg.clone());
                build_args.push(iter.next().ok_or("--arch requires a value")?.clone());
            }
            "--dry-run" => build_args.push(arg.clone()),
            _ => return Err(format!("unknown MSI option: {arg}")),
        }
    }
    let tag = tag.ok_or("--tag is required")?;
    let (version, channel) = crate::version::parse_tag(tag).ok_or("invalid release tag")?;
    let options = super::parse(&build_args)?;
    let arch = &options.arch;
    println!("Unsigned MSI: OpenTaskbar-{tag}-win-{arch}.msi (13 language transforms)");
    if options.dry_run {
        return Ok(());
    }
    if !cfg!(windows) {
        return Err("MSI packaging requires Windows".to_owned());
    }
    crate::version::run(Some(tag)).map_err(|errors| errors.join("\n"))?;
    let root = crate::repo_root();
    let commit = super::provenance::commit(&root)?;
    let cultures = cultures(&root)?;
    let payload = root.join(format!("artifacts/release/OpenTaskbar-{arch}.exe"));
    super::validate(&payload, if arch == "x64" { 0x8664 } else { 0x014c })?;
    super::provenance::check(&root, &payload, &commit, tag, None)?;
    let wix = resolve_wix(&root, install)?;
    let output = root.join("artifacts/msi-rust");
    fs::create_dir_all(&output).map_err(|error| error.to_string())?;
    let staging = output.join(format!("transform-build-{arch}-{}", std::process::id()));
    fs::create_dir(&staging).map_err(|error| error.to_string())?;
    let result: Result<(), String> = (|| {
        let license = root.join("LICENSE");
        let rtf = staging.join("License.rtf");
        let license_text = fs::read_to_string(&license).map_err(|error| error.to_string())?;
        fs::write(&rtf, license_rtf(&license_text)).map_err(|error| error.to_string())?;
        let field = u8::from(channel == "stable");
        let definitions = [
            format!("Platform={arch}"),
            format!("Version={version}.{field}"),
            format!("Payload={}", payload.display()),
            format!("Readme={}", root.join("README.md").display()),
            format!("License={}", license.display()),
            format!("LicenseRtf={}", rtf.display()),
            "DowngradeText=A newer version of OpenTaskbar is already installed.".to_owned(),
            "LaunchText=Launch OpenTaskbar".to_owned(),
        ];
        let wxs = root.join("packaging/msi/OpenTaskbar.wxs");
        let build = |culture: &str, destination: &Path| {
            let mut args = vec![
                "build",
                "-nologo",
                "-arch",
                arch.as_str(),
                "-ext",
                "WixToolset.UI.wixext",
            ];
            for definition in &definitions {
                args.extend(["-d", definition.as_str()]);
            }
            args.extend([
                "-pdbtype",
                "none",
                "-culture",
                culture,
                "-out",
                destination.to_str().ok_or("invalid MSI output path")?,
                wxs.to_str().ok_or("invalid WiX source path")?,
            ]);
            super::execute(&root, &wix, &args)
        };
        let base = format!("OpenTaskbar-{tag}-win-{arch}");
        let msi = staging.join(format!("{base}.msi"));
        build("en-US", &msi)?;
        let msi_path = msi.to_str().ok_or("invalid MSI path")?;
        let mut outputs = vec![msi.clone()];
        for culture in cultures.iter().filter(|name| name.as_str() != "en-US") {
            let localized = staging.join(format!("{culture}.msi"));
            let transform = staging.join(format!("{base}-{culture}.mst"));
            build(culture, &localized)?;
            super::execute(
                &root,
                &wix,
                &[
                    "msi",
                    "transform",
                    msi_path,
                    localized.to_str().ok_or("invalid localized MSI path")?,
                    "-out",
                    transform.to_str().ok_or("invalid transform path")?,
                    "-t",
                    "language",
                ],
            )?;
            outputs.push(transform);
        }
        // Preserve the existing intentional ICE61 and ICE91 exceptions.
        super::execute(
            &root,
            &wix,
            &["msi", "validate", msi_path, "-sice", "61", "-sice", "91"],
        )?;
        for path in &outputs {
            if !path.is_file() {
                return Err(format!("missing WiX output: {}", path.display()));
            }
        }
        if super::provenance::commit(&root)? != commit {
            return Err("source changed during MSI build".to_owned());
        }
        super::provenance::check(&root, &payload, &commit, tag, None)?;
        for path in outputs {
            let name = path.file_name().ok_or("invalid MSI artifact filename")?;
            let destination = output.join(name);
            fs::rename(&path, &destination).map_err(|error| error.to_string())?;
            super::provenance::record(&root, &destination, &commit, tag, Some(&payload))?;
        }
        Ok(())
    })();
    let cleanup = fs::remove_dir_all(&staging);
    result?;
    cleanup.map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_rtf_control_characters() {
        assert!(license_rtf("a{b}\\c\n").contains("a\\{b\\}\\\\c\\par "));
    }
}
