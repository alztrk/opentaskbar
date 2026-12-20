//! Cache only MSI files produced and validated with the same inputs and WiX toolchain.

use std::fs;
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::process::Command;

use sha2::{Digest, Sha256};

use super::archive::file_hash;

#[derive(PartialEq, Eq)]
pub(super) struct Inputs {
    key: String,
    pub(super) extension: PathBuf,
}

fn add_field(hash: &mut Sha256, value: &[u8]) {
    hash.update((value.len() as u64).to_le_bytes());
    hash.update(value);
}

fn collect_files(root: &Path, directory: &Path, files: &mut Vec<PathBuf>) -> Result<(), String> {
    for entry in fs::read_dir(directory).map_err(|error| error.to_string())? {
        let entry = entry.map_err(|error| error.to_string())?;
        let kind = entry.file_type().map_err(|error| error.to_string())?;
        if kind.is_dir() {
            collect_files(root, &entry.path(), files)?;
        } else if kind.is_file() {
            files.push(
                entry
                    .path()
                    .strip_prefix(root)
                    .map_err(|error| error.to_string())?
                    .to_owned(),
            );
            if files.len() > 2048 {
                return Err("WiX toolchain contains too many files to fingerprint".to_owned());
            }
        } else {
            return Err("WiX toolchain contains an unsupported file type".to_owned());
        }
    }
    Ok(())
}

fn add_directory(hash: &mut Sha256, root: &Path) -> Result<(), String> {
    let mut files = Vec::new();
    collect_files(root, root, &mut files)?;
    if files.is_empty() {
        return Err("WiX toolchain directory is empty".to_owned());
    }
    files.sort();
    for relative in files {
        add_field(hash, relative.as_os_str().as_encoded_bytes());
        add_field(hash, file_hash(&root.join(relative))?.as_bytes());
    }
    Ok(())
}

impl Inputs {
    pub(super) fn read(
        root: &Path,
        tag: &str,
        arch: &str,
        payload: &Path,
        wix: &Path,
        wix_version: &str,
        cultures: &[String],
    ) -> Result<Option<Self>, String> {
        // Other WiX installations still build normally. Cache only the standard
        // .NET tool layout whose managed assemblies and UI extension we can hash.
        // A relative executable can resolve differently under Windows process
        // search rules. Avoid caching when its actual location is unknown.
        if !wix.is_absolute() || !wix.is_file() {
            return Ok(None);
        }
        let Some(tool_dir) = wix.parent() else {
            return Ok(None);
        };
        let distribution = tool_dir.join(".store/wix").join(wix_version);
        let Some(home) = std::env::var_os("USERPROFILE") else {
            return Ok(None);
        };
        let extension_dir = PathBuf::from(home)
            .join(".wix/extensions/WixToolset.UI.wixext")
            .join(wix_version);
        let extension = extension_dir.join("wixext5/WixToolset.UI.wixext.dll");
        if !distribution.is_dir() || !extension.is_file() {
            return Ok(None);
        }
        let runtimes = match Command::new("dotnet").arg("--list-runtimes").output() {
            Ok(output) if output.status.success() => output,
            Ok(_) | Err(_) => {
                eprintln!("warning: cannot inspect .NET runtimes; MSI cache disabled");
                return Ok(None);
            }
        };
        let mut hash = Sha256::new();
        for value in ["msi-v1", tag, arch, wix_version] {
            add_field(&mut hash, value.as_bytes());
        }
        let generator = std::env::current_exe().map_err(|error| error.to_string())?;
        add_field(&mut hash, file_hash(&generator)?.as_bytes());
        let mut sources = vec![
            PathBuf::from("packaging/msi/OpenTaskbar.wxs"),
            PathBuf::from("README.md"),
            PathBuf::from("LICENSE"),
        ];
        for culture in cultures {
            sources.push(Path::new("packaging/msi/localization").join(format!("{culture}.wxl")));
        }
        for source in sources {
            add_field(&mut hash, source.as_os_str().as_encoded_bytes());
            add_field(&mut hash, file_hash(&root.join(source))?.as_bytes());
        }
        add_field(&mut hash, file_hash(payload)?.as_bytes());
        add_field(&mut hash, file_hash(wix)?.as_bytes());
        add_field(&mut hash, &runtimes.stdout);
        add_directory(&mut hash, &distribution)?;
        add_directory(&mut hash, &extension_dir)?;
        use std::fmt::Write as _;
        let mut key = String::with_capacity(64);
        for byte in hash.finalize() {
            write!(&mut key, "{byte:02x}").map_err(|error| error.to_string())?;
        }
        Ok(Some(Self { key, extension }))
    }

    pub(super) fn current(&self, stamp: &Path, output: &Path) -> Result<bool, String> {
        let file = match fs::File::open(stamp) {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(false),
            Err(error) => return Err(format!("cannot read MSI cache stamp: {error}")),
        };
        if !output.is_file() {
            return Ok(false);
        }
        let mut content = Vec::new();
        file.take(138)
            .read_to_end(&mut content)
            .map_err(|error| format!("cannot read MSI cache stamp: {error}"))?;
        Ok(content == format!("msi-v1\n{}\n{}\n", self.key, file_hash(output)?).as_bytes())
    }

    pub(super) fn save(&self, stamp: &Path, output: &Path) -> Result<(), String> {
        let parent = stamp.parent().ok_or("MSI cache stamp has no parent")?;
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        let content = format!("msi-v1\n{}\n{}\n", self.key, file_hash(output)?);
        let temporary = stamp.with_extension("tmp");
        fs::write(&temporary, content).map_err(|error| error.to_string())?;
        if let Err(error) = fs::rename(&temporary, stamp) {
            let cleanup = fs::remove_file(&temporary);
            return Err(format!(
                "cannot promote MSI cache stamp: {error}; cleanup: {cleanup:?}"
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toolchain_fingerprint_tracks_file_names_and_contents() {
        let stage = super::super::workspace::Stage::new(&std::env::temp_dir(), "msi-tools-test")
            .expect("test directory");
        let directory = stage.path().join("tools");
        fs::create_dir(&directory).expect("tools");
        let fingerprint = || {
            let mut hash = Sha256::new();
            add_directory(&mut hash, &directory).expect("fingerprint");
            hash.finalize().to_vec()
        };
        fs::write(directory.join("a.dll"), b"first").expect("first tool");
        let original = fingerprint();
        fs::write(directory.join("a.dll"), b"second").expect("changed tool");
        assert_ne!(original, fingerprint());
        fs::write(directory.join("a.dll"), b"first").expect("restore tool");
        assert_eq!(original, fingerprint());
        fs::rename(directory.join("a.dll"), directory.join("b.dll")).expect("rename tool");
        assert_ne!(original, fingerprint());
    }

    #[test]
    fn cache_checks_input_key_and_output_content() {
        let stage = super::super::workspace::Stage::new(&std::env::temp_dir(), "msi-cache-test")
            .expect("test directory");
        let stamp = stage.path().join("cache/x64.stamp");
        let output = stage.path().join("output.msi");
        let mut inputs = Inputs {
            key: "first".to_owned(),
            extension: stage.path().join("extension"),
        };
        fs::write(&output, b"validated MSI").expect("output");
        assert!(!inputs.current(&stamp, &output).expect("missing stamp"));
        inputs.save(&stamp, &output).expect("save");
        assert!(inputs.current(&stamp, &output).expect("current"));
        inputs.key = "second".to_owned();
        assert!(!inputs.current(&stamp, &output).expect("changed inputs"));
        inputs.key = "first".to_owned();
        fs::write(&output, b"corrupt MSI").expect("corrupt output");
        assert!(!inputs.current(&stamp, &output).expect("changed output"));
        fs::write(&stamp, b"corrupt stamp").expect("corrupt stamp");
        assert!(!inputs.current(&stamp, &output).expect("changed stamp"));
    }
}
