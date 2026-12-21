//! Precompresses the embedded locale catalogs.
//!
//! The 25 JSON catalogs are ~3.2 MB of highly compressible text that is linked
//! into the binary verbatim. Deflating each one at build time and inflating only
//! the active locale at runtime removes ~2.4 MB from the executable for a
//! sub-millisecond first-lookup cost. The raw JSON stays the checked-in source
//! of truth for translators and `cargo xtask gate locale`.

// Build-time failures are intentional configuration errors: a missing or
// unreadable catalog must abort the build instead of shipping a binary that
// cannot display a language.
#![allow(clippy::expect_used)]

use std::path::PathBuf;

fn main() {
    let locales = PathBuf::from("locales");
    println!("cargo:rerun-if-changed=locales");
    let out_dir = PathBuf::from(std::env::var_os("OUT_DIR").expect("cargo sets OUT_DIR"));

    let mut catalogs: Vec<PathBuf> = std::fs::read_dir(&locales)
        .expect("read the locales directory")
        .map(|entry| entry.expect("read a locale entry").path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "json")
        })
        .collect();
    catalogs.sort();

    for catalog in catalogs {
        println!("cargo:rerun-if-changed={}", catalog.display());
        let source = std::fs::read(&catalog).expect("read a locale catalog");
        let compressed = miniz_oxide::deflate::compress_to_vec_zlib(&source, 10);
        let name = catalog
            .file_name()
            .expect("locale catalogs have file names");
        let target = out_dir.join(format!("{}.deflate", name.to_string_lossy()));
        std::fs::write(&target, compressed).expect("write a compressed catalog");
    }
}
