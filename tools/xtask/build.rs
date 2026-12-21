//! Fingerprint the code and compiler that produce cached release packages.

use sha2::{Digest, Sha256};
use std::error::Error;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
#[cfg(not(test))]
use std::process::Command;

const COMMON: &[&str] = &[
    "build.rs",
    "Cargo.toml",
    "../../Cargo.toml",
    "../../Cargo.lock",
    "../../.cargo/config.toml",
];

// These source gates are independent of package generation and validation.
const SOURCE_GATES: &[&str] = &[
    "src/gate_batch.rs",
    "src/i18n_lint.rs",
    "src/policy.rs",
    "src/sources.rs",
];

const MSI: &[&str] = &[
    "src/msi_ice.rs",
    "src/release/installer.rs",
    "src/release/msi_cache.rs",
];

const MSIX: &[&str] = &[
    "../build-support/native_exe.rs",
    "src/release/store.rs",
    "src/release/msix_cache.rs",
];

fn add_field(hash: &mut Sha256, value: &[u8]) {
    hash.update((value.len() as u64).to_le_bytes());
    hash.update(value);
}

fn source_files(
    root: &Path,
    directory: &Path,
    files: &mut Vec<PathBuf>,
) -> Result<(), Box<dyn Error>> {
    for entry in std::fs::read_dir(directory)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_dir() {
            source_files(root, &entry.path(), files)?;
        } else if kind.is_file() && entry.path().extension().is_some_and(|ext| ext == "rs") {
            files.push(entry.path().strip_prefix(root)?.to_owned());
        } else if !kind.is_file() {
            return Err("unsupported package generator source file type".into());
        }
    }
    Ok(())
}

fn contains_path(paths: &[&str], path: &Path) -> bool {
    paths.iter().any(|name| Path::new(name) == path)
}

fn fingerprint(
    directory: &Path,
    context: &Sha256,
    sources: &[PathBuf],
    files: &[&str],
) -> Result<String, Box<dyn Error>> {
    let mut hash = context.clone();
    for name in COMMON.iter().chain(files) {
        println!("cargo:rerun-if-changed={name}");
        let contents = std::fs::read(directory.join(name))
            .map_err(|error| format!("cannot read package generator input {name}: {error}"))?;
        add_field(&mut hash, name.as_bytes());
        add_field(&mut hash, &contents);
    }
    for source in sources {
        if contains_path(SOURCE_GATES, source)
            || contains_path(MSI, source)
            || contains_path(MSIX, source)
        {
            continue;
        }
        add_field(&mut hash, source.as_os_str().as_encoded_bytes());
        add_field(&mut hash, &std::fs::read(directory.join(source))?);
    }
    let mut digest = String::with_capacity(64);
    for byte in hash.finalize() {
        write!(&mut digest, "{byte:02x}")?;
    }
    Ok(digest)
}

#[cfg(not(test))]
fn main() -> Result<(), Box<dyn Error>> {
    let directory = PathBuf::from(
        std::env::var_os("CARGO_MANIFEST_DIR").ok_or("missing Cargo manifest directory")?,
    );
    println!("cargo:rerun-if-changed=src");
    let mut sources = Vec::new();
    source_files(&directory, &directory.join("src"), &mut sources)?;
    sources.sort();
    println!("cargo:rerun-if-env-changed=RUSTC");
    let rustc = std::env::var_os("RUSTC").ok_or("missing Cargo compiler")?;
    let compiler = Command::new(&rustc).arg("-vV").output()?;
    if !compiler.status.success() {
        return Err("cannot identify the Cargo compiler".into());
    }

    let mut context = Sha256::new();
    // The executable embeds the manifest directory, which determines the release root.
    add_field(&mut context, directory.as_os_str().as_encoded_bytes());
    add_field(&mut context, rustc.as_encoded_bytes());
    add_field(&mut context, &compiler.stdout);
    for name in [
        "TARGET",
        "PROFILE",
        "OPT_LEVEL",
        "DEBUG",
        "CARGO_ENCODED_RUSTFLAGS",
        "RUSTC_WRAPPER",
        "RUSTC_WORKSPACE_WRAPPER",
    ] {
        println!("cargo:rerun-if-env-changed={name}");
        add_field(&mut context, name.as_bytes());
        let value = std::env::var_os(name).unwrap_or_default();
        add_field(&mut context, value.as_encoded_bytes());
    }
    let mut features: Vec<_> = std::env::vars_os()
        .filter(|(name, _)| name.to_string_lossy().starts_with("CARGO_FEATURE_"))
        .collect();
    features.sort();
    for (name, value) in features {
        add_field(&mut context, name.as_encoded_bytes());
        add_field(&mut context, value.as_encoded_bytes());
    }

    // Keep the two generators independent. Their input lists must include every
    // source module that can change package generation or validation.
    let msi = fingerprint(&directory, &context, &sources, MSI)?;
    let msix = fingerprint(&directory, &context, &sources, MSIX)?;
    let archive = fingerprint(&directory, &context, &[], &["src/release/archive.rs"])?;
    println!("cargo:rustc-env=OPENTASKBAR_MSI_GENERATOR_HASH={msi}");
    println!("cargo:rustc-env=OPENTASKBAR_MSIX_GENERATOR_HASH={msix}");
    println!("cargo:rustc-env=OPENTASKBAR_ARCHIVE_GENERATOR_HASH={archive}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::release::workspace::Stage;

    fn fingerprints(directory: &Path) -> [String; 2] {
        let mut sources = Vec::new();
        source_files(directory, &directory.join("src"), &mut sources).expect("sources");
        sources.sort();
        let context = Sha256::new();
        [
            fingerprint(directory, &context, &sources, MSI).expect("MSI fingerprint"),
            fingerprint(directory, &context, &sources, MSIX).expect("MSIX fingerprint"),
        ]
    }

    #[test]
    fn package_fingerprints_track_only_their_inputs() {
        let stage =
            Stage::new(&std::env::temp_dir(), "package-fingerprint-test").expect("test directory");
        let directory = stage.path().join("tools/xtask");
        std::fs::create_dir_all(&directory).expect("manifest directory");
        for name in COMMON.iter().chain(SOURCE_GATES).chain(MSI).chain(MSIX) {
            let path = directory.join(name);
            std::fs::create_dir_all(path.parent().expect("parent")).expect("input directory");
            std::fs::write(path, name).expect("input");
        }
        let initial = fingerprints(&directory);
        std::fs::write(directory.join("src/gate_batch.rs"), "changed gate").expect("gate");
        assert_eq!(initial, fingerprints(&directory));
        std::fs::write(directory.join("src/release/installer.rs"), "changed MSI").expect("MSI");
        let msi = fingerprints(&directory);
        assert_ne!(initial[0], msi[0]);
        assert_eq!(initial[1], msi[1]);
        std::fs::write(directory.join("src/release/store.rs"), "changed MSIX").expect("MSIX");
        let msix = fingerprints(&directory);
        assert_eq!(msi[0], msix[0]);
        assert_ne!(msi[1], msix[1]);
        std::fs::write(directory.join("src/new_module.rs"), "new shared input").expect("module");
        let shared = fingerprints(&directory);
        assert_ne!(msix[0], shared[0]);
        assert_ne!(msix[1], shared[1]);
    }
}
