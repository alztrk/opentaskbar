//! Generate package-manager descriptors from verified release checksums.

use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use serde_json::json;

pub(super) fn run(args: &[String]) -> Result<(), String> {
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        println!("Usage: cargo xtask release manifests [--tag TAG]");
        return Ok(());
    }
    let [flag, tag] = args else {
        return Err("expected --tag TAG".to_owned());
    };
    if flag != "--tag" {
        return Err("expected --tag TAG".to_owned());
    }
    let output = crate::repo_root().join("artifacts/release");
    generate(&output, tag)
}

fn render(output: &Path, tag: &str) -> Result<[(&'static str, String); 4], String> {
    let (version, _) = crate::version::parse_tag(tag).ok_or("invalid release tag")?;
    let checksums =
        fs::read_to_string(output.join("checksums.txt")).map_err(|error| error.to_string())?;
    let lookup = |name: &str| {
        checksums
            .lines()
            .find_map(|line| {
                let (hash, asset) = line.split_once(" *")?;
                (asset == name).then_some(hash)
            })
            .ok_or_else(|| format!("missing checksum: {name}"))
    };
    let base = "https://github.com/alztrk/opentaskbar/releases/download";
    let common = format!("PackageIdentifier: OpenTaskbar.OpenTaskbar\nPackageVersion: {version}\n");
    let mut installer = format!("{common}InstallerType: wix\nScope: user\nInstallers:\n");
    for arch in ["x64", "x86"] {
        let name = format!("OpenTaskbar-{tag}-win-{arch}.msi");
        let hash = lookup(&name)?;
        writeln!(
            installer,
            "- Architecture: {arch}\n  InstallerUrl: {base}/{tag}/{name}\n  InstallerSha256: {hash}"
        )
        .map_err(|error| error.to_string())?;
    }
    installer.push_str("ManifestType: installer\nManifestVersion: 1.10.0\n");
    let locale = format!(
        "{common}PackageLocale: en-US\nPublisher: alztrk\nPackageName: OpenTaskbar\nLicense: MIT\nShortDescription: A customizable Windows desktop dock.\nManifestVersion: 1.10.0\n"
    );
    let default = format!("{locale}ManifestType: defaultLocale\n");
    let version_manifest =
        format!("{common}DefaultLocale: en-US\nManifestType: version\nManifestVersion: 1.10.0\n");
    let mut architectures = serde_json::Map::new();
    for (key, arch) in [("64bit", "x64"), ("32bit", "x86")] {
        let name = format!("OpenTaskbar-{tag}-win-{arch}.zip");
        architectures.insert(
            key.to_owned(),
            json!({
                "url": format!("{base}/{tag}/{name}"),
                "hash": lookup(&name)?
            }),
        );
    }
    let scoop = json!({
        "version": version,
        "description": "A customizable Windows desktop dock",
        "homepage": "https://github.com/alztrk/opentaskbar",
        "license": "MIT",
        "architecture": architectures,
        "bin": "OpenTaskBar.exe",
        "shortcuts": [["OpenTaskBar.exe", "OpenTaskbar"]]
    });
    Ok([
        ("winget-installer.yaml", installer),
        ("winget-default.yaml", default),
        ("winget-version.yaml", version_manifest),
        (
            "scoop.json",
            serde_json::to_string_pretty(&scoop).map_err(|error| error.to_string())?,
        ),
    ])
}

pub(super) fn verify_expected(output: &Path, tag: &str) -> Result<(), String> {
    for (suffix, expected) in render(output, tag)? {
        let path = output.join(format!("OpenTaskbar-{tag}-{suffix}"));
        let actual = fs::read_to_string(&path).map_err(|error| error.to_string())?;
        if actual != expected {
            return Err(format!(
                "descriptor differs from generated content: {}",
                path.display()
            ));
        }
    }
    Ok(())
}

pub(super) fn generate(output: &Path, tag: &str) -> Result<(), String> {
    super::archive::verify(output)?;
    for (suffix, content) in render(output, tag)? {
        let path = output.join(format!("OpenTaskbar-{tag}-{suffix}"));
        let temp = path.with_extension(format!("{}.tmp", std::process::id()));
        fs::write(&temp, content).map_err(|error| error.to_string())?;
        fs::rename(&temp, &path).map_err(|error| error.to_string())?;
    }
    verify_expected(output, tag)?;
    let message = crate::manifests::run(
        Some(tag.to_owned()),
        Some(output.to_string_lossy().into_owned()),
    )
    .map_err(|errors| errors.join("\n"))?;
    println!("{message}");
    Ok(())
}

pub(super) fn validate_command(args: &[String]) -> Result<(), String> {
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        println!("Usage: cargo xtask release validate-manifests [--tag TAG]");
        return Ok(());
    }
    let tag = crate::option(args, "tag").ok_or("--tag is required")?;
    crate::version::parse_tag(&tag).ok_or("invalid release tag")?;
    let root = crate::repo_root();
    let output = root.join("artifacts/release");
    super::archive::verify(&output)?;
    verify_expected(&output, &tag)?;
    crate::manifests::run(Some(tag.clone()), None).map_err(|errors| errors.join("\n"))?;
    let stage = super::workspace::Stage::new(&root.join("artifacts"), "winget-validate")?;
    for (suffix, name) in [
        ("winget-version.yaml", "OpenTaskbar.OpenTaskbar.yaml"),
        (
            "winget-installer.yaml",
            "OpenTaskbar.OpenTaskbar.installer.yaml",
        ),
        (
            "winget-default.yaml",
            "OpenTaskbar.OpenTaskbar.locale.en-US.yaml",
        ),
    ] {
        fs::copy(
            output.join(format!("OpenTaskbar-{tag}-{suffix}")),
            stage.path().join(name),
        )
        .map_err(|error| error.to_string())?;
    }
    super::execute(
        &root,
        Path::new("winget"),
        &[
            "validate",
            stage
                .path()
                .to_str()
                .ok_or("invalid validation directory")?,
        ],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_required_descriptors_and_detects_changes() {
        let stage = super::super::workspace::Stage::new(&std::env::temp_dir(), "descriptor-test")
            .expect("test directory");
        let output = stage.path();
        let tag = "v1.2.3-stable";
        let mut checksums = String::new();
        for arch in ["x64", "x86"] {
            for ext in ["zip", "msi"] {
                writeln!(
                    checksums,
                    "{} *OpenTaskbar-{tag}-win-{arch}.{ext}",
                    "a".repeat(64)
                )
                .expect("checksum row");
            }
        }
        fs::write(output.join("checksums.txt"), checksums).expect("checksums");
        let generated = render(output, tag).expect("render descriptors");
        for (suffix, content) in generated {
            fs::write(output.join(format!("OpenTaskbar-{tag}-{suffix}")), content)
                .expect("descriptor fixture");
        }
        assert!(verify_expected(output, tag).is_ok());
        assert!(
            crate::manifests::run(
                Some(tag.to_owned()),
                Some(output.to_string_lossy().into_owned())
            )
            .is_ok()
        );
        let path = output.join(format!("OpenTaskbar-{tag}-winget-version.yaml"));
        let content = fs::read_to_string(&path).expect("version manifest");
        assert!(content.contains("ManifestType: version"));
        assert!(content.contains("DefaultLocale: en-US"));
        fs::write(
            path,
            content.replace("DefaultLocale: en-US", "DefaultLocale: tr-TR"),
        )
        .expect("modified manifest");
        assert!(verify_expected(output, tag).is_err());
    }
}
