//! Bind release artifacts to a clean source checkout and their exact payload.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};

pub(super) fn commit(root: &Path) -> Result<String, String> {
    let git = |args: &[&str]| {
        let result = Command::new("git")
            .args(args)
            .current_dir(root)
            .output()
            .map_err(|error| format!("Git is required: {error}"))?;
        if !result.status.success() {
            return Err(String::from_utf8_lossy(&result.stderr).into_owned());
        }
        Ok(String::from_utf8_lossy(&result.stdout).trim().to_owned())
    };
    if !git(&["status", "--porcelain", "--untracked-files=normal"])?.is_empty() {
        return Err("release production requires a clean Git checkout".to_owned());
    }
    git(&["rev-parse", "HEAD"])
}

fn stamp(root: &Path, artifact: &Path) -> Result<PathBuf, String> {
    let name = artifact
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("invalid artifact name")?;
    Ok(root
        .join("artifacts/release-provenance")
        .join(format!("{name}.json")))
}

fn metadata(
    artifact: &Path,
    commit: &str,
    tag: &str,
    payload: Option<&Path>,
) -> Result<Value, String> {
    Ok(json!({
        "commit": commit,
        "tag": tag,
        "sha256": super::archive::file_hash(artifact)?,
        "payloadSha256": payload.map(super::archive::file_hash).transpose()?,
    }))
}

pub(super) fn record(
    root: &Path,
    artifact: &Path,
    commit: &str,
    tag: &str,
    payload: Option<&Path>,
) -> Result<(), String> {
    let path = stamp(root, artifact)?;
    let parent = path.parent().ok_or("missing provenance directory")?;
    fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    let value = metadata(artifact, commit, tag, payload)?;
    let temp = path.with_extension(format!("{}.tmp", std::process::id()));
    fs::write(
        &temp,
        serde_json::to_vec(&value).map_err(|error| error.to_string())?,
    )
    .map_err(|error| error.to_string())?;
    fs::rename(&temp, &path).map_err(|error| error.to_string())
}

pub(super) fn check(
    root: &Path,
    artifact: &Path,
    commit: &str,
    tag: &str,
    payload: Option<&Path>,
) -> Result<(), String> {
    let path = stamp(root, artifact)?;
    let bytes = fs::read(&path).map_err(|error| {
        format!(
            "missing artifact provenance for {}: {error}; rebuild it",
            artifact.display()
        )
    })?;
    let actual: Value = serde_json::from_slice(&bytes).map_err(|error| error.to_string())?;
    if actual != metadata(artifact, commit, tag, payload)? {
        return Err(format!(
            "stale or modified artifact: {}; rebuild it",
            artifact.display()
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_wrong_commit_and_changed_payload() {
        let stage = super::super::workspace::Stage::new(&std::env::temp_dir(), "provenance-test")
            .expect("temporary test directory");
        let root = stage.path();
        let payload = root.join("payload.exe");
        let installer = root.join("installer.msi");
        fs::write(&payload, b"payload").expect("fixture");
        fs::write(&installer, b"installer").expect("fixture");
        record(
            root,
            &installer,
            "commit-one",
            "v1.2.3-0123abcd",
            Some(&payload),
        )
        .expect("stamp");
        assert!(
            check(
                root,
                &installer,
                "commit-one",
                "v1.2.3-0123abcd",
                Some(&payload)
            )
            .is_ok()
        );
        assert!(
            check(
                root,
                &installer,
                "commit-two",
                "v1.2.3-0123abcd",
                Some(&payload)
            )
            .is_err()
        );
        fs::write(&payload, b"other").expect("modified payload");
        assert!(
            check(
                root,
                &installer,
                "commit-one",
                "v1.2.3-0123abcd",
                Some(&payload)
            )
            .is_err()
        );
    }
}
