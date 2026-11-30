//! Shared strict option contract for the native release commands.

use std::collections::BTreeSet;

pub(super) fn validate(command: &str, args: &[String]) -> Result<(), String> {
    let (values, flags): (&[&str], &[&str]) = match command {
        "build" => (&["--arch"], &["--skip-target-install", "--dry-run"]),
        "msi" => (&["--arch", "--tag"], &["--install-tool", "--dry-run"]),
        "msix" => (&["--arch", "--tag"], &["--dry-run"]),
        "package" => (
            &["--tag", "--commit"],
            &["--complete", "--prerelease", "--dry-run"],
        ),
        "all" => (
            &["--tag", "--commit"],
            &[
                "--install-tool",
                "--skip-target-install",
                "--prerelease",
                "--dry-run",
            ],
        ),
        "manifests" | "validate-manifests" => (&["--tag"], &[]),
        "clean" => (&[], &["--yes", "--dry-run"]),
        "verify" => (&["--tag", "--commit"], &["--complete"]),
        "doctor" | "tag" => (&[], &[]),
        _ => return Err(format!("unknown release command: {command}; use --help")),
    };
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        return Ok(());
    }
    let mut seen = BTreeSet::new();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if !seen.insert(arg.as_str()) {
            return Err(format!("duplicate option: {arg}"));
        }
        if values.contains(&arg.as_str()) {
            let value = iter
                .next()
                .ok_or_else(|| format!("{arg} requires a value"))?;
            if value.is_empty() || value.starts_with('-') {
                return Err(format!("{arg} requires a value"));
            }
        } else if !flags.contains(&arg.as_str()) {
            return Err(format!("unknown option for {command}: {arg}"));
        }
    }
    if command != "verify" && values.contains(&"--tag") && !seen.contains("--tag") {
        return Err(format!("{command} requires --tag TAG"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_duplicate_missing_and_unknown_options() {
        for args in [
            vec!["--tag"],
            vec!["--tag", "--dry-run"],
            vec!["--tag", "v1.0.0-stable", "--extra"],
            vec!["--tag", "v1.0.0-stable", "--tag", "v1.0.0-stable"],
        ] {
            let args = args.into_iter().map(str::to_owned).collect::<Vec<_>>();
            assert!(validate("package", &args).is_err());
        }
    }
}
