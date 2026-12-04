//! Microsoft Store packaging. No local signing or certificate purchase required.

use std::fs;
use std::path::{Path, PathBuf};

pub(super) fn sdk_tool() -> Result<PathBuf, String> {
    let base = std::env::var_os("ProgramFiles(x86)").ok_or("ProgramFiles(x86) is unavailable")?;
    let bin = PathBuf::from(base).join("Windows Kits/10/bin");
    let mut candidates = Vec::new();
    for entry in fs::read_dir(bin).map_err(|error| error.to_string())? {
        let entry = entry.map_err(|error| error.to_string())?;
        let version = entry
            .file_name()
            .to_string_lossy()
            .split('.')
            .map(str::parse::<u32>)
            .collect::<Result<Vec<_>, _>>();
        let tool = entry.path().join("x64/makeappx.exe");
        if let Ok(version) = version
            && tool.is_file()
        {
            candidates.push((version, tool));
        }
    }
    candidates.sort();
    candidates
        .pop()
        .map(|(_, path)| path)
        .ok_or_else(|| "Install the Windows SDK (MakeAppx.exe)".to_owned())
}

fn copy_tree(source: &Path, destination: &Path) -> std::io::Result<()> {
    fs::create_dir_all(destination)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let target = destination.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_tree(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

fn attribute(xml: &str, name: &str, value: &str) -> Result<String, String> {
    let doc = roxmltree::Document::parse(xml).map_err(|error| error.to_string())?;
    let identity = doc
        .root_element()
        .children()
        .find(|node| node.has_tag_name("Identity"))
        .ok_or("missing MSIX Identity")?;
    let range = identity
        .attribute_node(name)
        .ok_or_else(|| format!("missing Identity {name}"))?
        .range_value();
    let mut updated = xml.to_owned();
    updated.replace_range(range, value);
    roxmltree::Document::parse(&updated).map_err(|error| error.to_string())?;
    Ok(updated)
}

pub(super) fn run(args: &[String]) -> Result<(), String> {
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        println!("Usage: cargo xtask release msix [--tag TAG] [--arch x64|x86] [--dry-run]");
        return Ok(());
    }
    let mut build_args = Vec::new();
    let mut tag = None;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if arg == "--tag" {
            tag = Some(iter.next().ok_or("--tag requires a value")?.as_str());
        } else {
            build_args.push(arg.clone());
            if arg == "--arch" {
                build_args.push(iter.next().ok_or("--arch requires a value")?.clone());
            }
        }
    }
    let tag = tag.ok_or("--tag is required")?;
    let (version, _) = crate::version::parse_tag(tag).ok_or("invalid release tag")?;
    let options = super::parse(&build_args)?;
    let version = format!("{version}.0");
    let arch = &options.arch;
    println!("Unsigned Store MSIX: OpenTaskbar_{version}_{arch}.msix");
    if options.dry_run {
        return Ok(());
    }
    if !cfg!(windows) {
        return Err("MSIX packaging requires Windows".to_owned());
    }
    crate::version::run(Some(tag)).map_err(|errors| errors.join("\n"))?;
    let root = crate::repo_root();
    let commit = super::provenance::commit(&root)?;
    let tool = sdk_tool()?;
    let machine = if arch == "x64" { 0x8664 } else { 0x014c };
    let payload = root.join(format!("artifacts/release/OpenTaskbar-{arch}.exe"));
    let settings_payload = root.join(format!("artifacts/release/OpenTaskbarSettings-{arch}.exe"));
    super::validate(&payload, machine)?;
    super::validate(&settings_payload, machine)?;
    super::provenance::check(&root, &payload, &commit, tag, &[])?;
    super::provenance::check(&root, &settings_payload, &commit, tag, &[])?;
    let output = root.join("artifacts/msix-rust");
    fs::create_dir_all(&output).map_err(|error| error.to_string())?;
    let staging = output.join(format!("staging-{arch}-{}", std::process::id()));
    fs::create_dir(&staging).map_err(|error| error.to_string())?;
    let destination = output.join(format!("OpenTaskbar_{version}_{arch}.msix"));
    let temporary = output.join(format!(".msix-{arch}-{}.tmp.msix", std::process::id()));
    let result: Result<(), String> = (|| {
        fs::copy(&payload, staging.join("OpenTaskBar.exe")).map_err(|e| e.to_string())?;
        fs::copy(&settings_payload, staging.join("OpenTaskBarSettings.exe"))
            .map_err(|e| e.to_string())?;
        fs::copy(root.join("README.md"), staging.join("README.md")).map_err(|e| e.to_string())?;
        copy_tree(&root.join("packaging/msix/Assets"), &staging.join("Assets"))
            .map_err(|e| e.to_string())?;
        let xml = fs::read_to_string(root.join("packaging/msix/AppxManifest.Rust.xml"))
            .map_err(|e| e.to_string())?;
        let xml = attribute(
            &attribute(&xml, "Version", &version)?,
            "ProcessorArchitecture",
            arch,
        )?;
        fs::write(staging.join("AppxManifest.xml"), xml).map_err(|e| e.to_string())?;
        super::execute(
            &root,
            &tool,
            &[
                "pack",
                "/d",
                staging.to_str().ok_or("invalid staging path")?,
                "/p",
                temporary.to_str().ok_or("invalid output path")?,
                "/o",
            ],
        )?;
        if super::provenance::commit(&root)? != commit {
            return Err("source changed during MSIX build".to_owned());
        }
        super::provenance::check(&root, &payload, &commit, tag, &[])?;
        super::provenance::check(&root, &settings_payload, &commit, tag, &[])?;
        fs::rename(&temporary, &destination).map_err(|error| error.to_string())?;
        super::provenance::record(
            &root,
            &destination,
            &commit,
            tag,
            &[&payload, &settings_payload],
        )
    })();
    let cleanup = fs::remove_dir_all(&staging);
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result?;
    cleanup.map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_identity_only() {
        let xml = r#"<Package><Identity Version="1.0.0.0" ProcessorArchitecture="x64"/></Package>"#;
        assert_eq!(
            attribute(xml, "Version", "2.0.0.0").as_deref(),
            Ok(r#"<Package><Identity Version="2.0.0.0" ProcessorArchitecture="x64"/></Package>"#)
        );
    }
}
