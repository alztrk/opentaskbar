//! Release version gate: tag <-> Cargo workspace version <-> MSIX identity.
//! Formerly `scripts/check-release-version.ps1`.

use std::fs;

use crate::repo_root;

pub(crate) fn parse_tag(tag: &str) -> Option<(&str, &str)> {
    let rest = tag.strip_prefix('v')?;
    let (base, channel) = rest.split_once('-')?;
    let numeric = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    let parts: Vec<&str> = base.split('.').collect();
    if parts.len() != 3 || !parts.iter().all(|part| numeric(part)) {
        return None;
    }
    let channel_ok = if channel == "stable" {
        true
    } else {
        channel.strip_prefix("dev").is_some_and(|suffix| {
            suffix.is_empty() || suffix.strip_prefix('.').is_some_and(numeric)
        })
    };
    channel_ok.then_some((base, channel))
}

fn cargo_workspace_version(text: &str) -> Option<String> {
    let table = text.parse::<toml::Table>().ok()?;
    table
        .get("workspace")?
        .get("package")?
        .get("version")?
        .as_str()
        .map(str::to_owned)
}

fn msix_identity_version(text: &str) -> Option<String> {
    let doc = roxmltree::Document::parse(text).ok()?;
    let root = doc.root_element();
    let identity = if root.has_tag_name("Identity") {
        root
    } else {
        root.children().find(|node| node.has_tag_name("Identity"))?
    };
    identity.attribute("Version").map(str::to_owned)
}

fn read(path: &std::path::Path) -> Result<String, String> {
    fs::read_to_string(path).map_err(|error| format!("Cannot read {}: {error}", path.display()))
}

pub fn run(tag_override: Option<&str>) -> Result<String, Vec<String>> {
    let tag = tag_override
        .map(str::to_owned)
        .or_else(|| std::env::var("GITHUB_REF_NAME").ok())
        .or_else(|| std::env::var("RELEASE_TAG").ok())
        .ok_or_else(|| {
            vec!["No release tag supplied (--tag, GITHUB_REF_NAME or RELEASE_TAG).".to_owned()]
        })?;
    let Some((base, channel)) = parse_tag(&tag) else {
        return Err(vec![format!(
            "Tag must look like v0.3.5-dev, v0.3.5-dev.2 or v0.3.5-stable (got: {tag})."
        )]);
    };

    let root = repo_root();
    let cargo_path = root.join("Cargo.toml");
    let msix_path = root.join("packaging/msix/AppxManifest.Rust.xml");
    let mut failures = Vec::new();
    let cargo_text = match read(&cargo_path) {
        Ok(text) => text,
        Err(error) => return Err(vec![error]),
    };
    let msix_text = match read(&msix_path) {
        Ok(text) => text,
        Err(error) => return Err(vec![error]),
    };
    let cargo_version =
        cargo_workspace_version(&cargo_text).unwrap_or_else(|| "<missing>".to_owned());
    let msix_version = msix_identity_version(&msix_text).unwrap_or_else(|| "<missing>".to_owned());

    let expected_cargo = format!("{base}-{channel}");
    let expected_msix = format!("{base}.0");
    if cargo_version != expected_cargo {
        failures.push(format!(
            "Tag version {expected_cargo} does not match Cargo workspace version {cargo_version}."
        ));
    }
    if msix_version != expected_msix {
        failures.push(format!(
            "Rust MSIX identity version {msix_version} != {expected_msix}"
        ));
    }
    if !failures.is_empty() {
        return Err(failures);
    }
    Ok(format!(
        "Version gate OK: tag={tag} channel={channel} cargo={cargo_version} rust-msix={msix_version}"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tag_parses_dev_stable_and_numeric_dev_channel() {
        assert_eq!(parse_tag("v0.3.5-dev"), Some(("0.3.5", "dev")));
        assert_eq!(parse_tag("v0.3.5-dev.2"), Some(("0.3.5", "dev.2")));
        assert_eq!(parse_tag("v0.3.5-stable"), Some(("0.3.5", "stable")));
        assert_eq!(parse_tag("0.3.5-dev"), None);
        assert_eq!(parse_tag("v0.3-dev"), None);
        assert_eq!(parse_tag("v0.3.5-dev.1.2"), None);
        assert_eq!(parse_tag("v0.3.5-preview"), None);
    }

    #[test]
    fn version_sources_are_read_from_their_declared_sections() {
        let cargo =
            "[workspace]\nversion = \"9.9.9\"\n\n[workspace.package]\nversion = \"0.3.5-dev.1\"\n";
        assert_eq!(
            cargo_workspace_version(cargo).as_deref(),
            Some("0.3.5-dev.1")
        );
        let msix =
            "<Identity\n Name=\"X\"\n Version=\"0.3.5.0\"\n ProcessorArchitecture=\"x64\" />";
        assert_eq!(msix_identity_version(msix).as_deref(), Some("0.3.5.0"));
    }
}
