//! Compiles canonical translator-facing JSON catalogs into a compact,
//! zero-parse, zero-allocation binary table (`catalogs.bin`) plus typed key
//! identifiers (`catalogs.rs`).
//!
//! Layout of `catalogs.bin` (little-endian, immutable `.rdata`):
//! - Header (44 bytes):
//!   - `[0..4]`   magic `b"OTL2"`
//!   - `[4..6]`   `num_langs: u16`
//!   - `[6..8]`   `num_keys: u16`
//!   - `[8..12]`  `offsets_pos: u32` (`num_langs * num_keys` x `u32` byte offsets into `values_blob`)
//!   - `[12..16]` `lens_pos: u32`    (`num_langs * num_keys` x `u16` byte lengths in `values_blob`)
//!   - `[16..20]` `values_blob_pos: u32`
//!   - `[20..24]` `values_blob_len: u32`
//!   - `[24..28]` `full_keys_pos: u32` (`num_keys` sorted records: `offset: u32, len: u16, id: u16`)
//!   - `[28..32]` `leaf_keys_pos: u32` (`num_keys` sorted records: `offset: u32, len: u16, id: u16`)
//!   - `[32..36]` `keys_blob_pos: u32`
//!   - `[36..40]` `keys_blob_len: u32`
//!   - `[40..44]` `default_lang_index: u32`
//!
//! The raw JSON files remain the checked-in source of truth for translators and
//! `cargo xtask gate locale`.

// Build-time failures are intentional configuration errors: a missing, duplicate,
// or invalid catalog must abort the build instead of shipping broken text.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

use serde::de::{Deserialize, Deserializer, MapAccess, Visitor};
use std::collections::{BTreeMap, HashMap};
use std::fmt::{self, Write as _};
use std::fs;
use std::path::{Path, PathBuf};

/// Nested map that rejects duplicate JSON keys at both category and leaf levels.
struct StrictCatalog(BTreeMap<String, BTreeMap<String, String>>);

impl<'de> Deserialize<'de> for StrictCatalog {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct OuterVisitor;
        impl<'de> Visitor<'de> for OuterVisitor {
            type Value = BTreeMap<String, BTreeMap<String, String>>;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a nested object of category -> key -> string")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut out = BTreeMap::new();
                while let Some(category) = map.next_key::<String>()? {
                    if out.contains_key(&category) {
                        return Err(serde::de::Error::custom(format!(
                            "duplicate category `{category}`"
                        )));
                    }
                    let inner = map.next_value::<StrictInner>()?.0;
                    out.insert(category, inner);
                }
                Ok(out)
            }
        }
        Ok(Self(deserializer.deserialize_map(OuterVisitor)?))
    }
}

struct StrictInner(BTreeMap<String, String>);

impl<'de> Deserialize<'de> for StrictInner {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct InnerVisitor;
        impl<'de> Visitor<'de> for InnerVisitor {
            type Value = BTreeMap<String, String>;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("an object mapping key names to strings")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut out = BTreeMap::new();
                while let Some(key) = map.next_key::<String>()? {
                    if out.contains_key(&key) {
                        return Err(serde::de::Error::custom(format!("duplicate key `{key}`")));
                    }
                    let val = map.next_value::<String>()?;
                    out.insert(key, val);
                }
                Ok(out)
            }
        }
        Ok(Self(deserializer.deserialize_map(InnerVisitor)?))
    }
}

fn write_if_changed(path: &Path, bytes: &[u8]) {
    if let Ok(existing) = fs::read(path)
        && existing == bytes
    {
        return;
    }
    fs::write(path, bytes).expect("write generated localization artifact");
}

fn main() {
    let locales_dir = PathBuf::from("locales");
    println!("cargo:rerun-if-changed=locales");
    let out_dir = PathBuf::from(std::env::var_os("OUT_DIR").expect("cargo sets OUT_DIR"));

    let mut catalog_paths: Vec<(String, PathBuf)> = fs::read_dir(&locales_dir)
        .expect("read the locales directory")
        .map(|entry| entry.expect("read a locale entry").path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .map(|path| {
            let tag = path
                .file_stem()
                .expect("catalog file stem")
                .to_string_lossy()
                .into_owned();
            (tag, path)
        })
        .collect();
    catalog_paths.sort_by(|a, b| a.0.cmp(&b.0));

    assert!(
        !catalog_paths.is_empty(),
        "locales directory contains no JSON catalogs"
    );

    // Flatten each catalog into `category.key -> value`, rejecting duplicate keys.
    let mut catalogs: Vec<(String, BTreeMap<String, String>)> =
        Vec::with_capacity(catalog_paths.len());
    let mut key_to_cat: BTreeMap<String, String> = BTreeMap::new();
    for (tag, path) in &catalog_paths {
        println!("cargo:rerun-if-changed={}", path.display());
        let raw = fs::read_to_string(path).expect("read locale catalog");
        let parsed: StrictCatalog = serde_json::from_str(&raw)
            .unwrap_or_else(|err| panic!("invalid catalog {}: {err}", path.display()));
        let mut flat = BTreeMap::new();
        for (cat, entries) in parsed.0 {
            for (leaf, val) in entries {
                let full = format!("{cat}.{leaf}");
                if let Some(prev) = flat.insert(full.clone(), val) {
                    panic!("{tag}: duplicate flattened key {full} (prev={prev:?})");
                }
                if tag == "en-US" {
                    assert!(
                        key_to_cat.insert(leaf.clone(), cat.clone()).is_none(),
                        "en-US has duplicate leaf key `{leaf}` across categories"
                    );
                }
            }
        }
        catalogs.push((tag.clone(), flat));
    }

    // Reject `.` inside categories or leaf names so `resolve_key_id`'s
    // dot-routing invariant (`category.leaf` vs `leaf`) can never be violated.
    for (tag, flat) in &catalogs {
        for full in flat.keys() {
            assert_eq!(
                full.matches('.').count(),
                1,
                "{tag}: key `{full}` must contain exactly one dot separating category and leaf"
            );
        }
    }

    // Verify `src/i18n.rs`'s `languages!` macro matches the sorted JSON catalog
    // tags so `LocaleId` indices never silently drift from `catalogs.bin`.
    let i18n_src = fs::read_to_string("src/i18n.rs").expect("read src/i18n.rs");
    println!("cargo:rerun-if-changed=src/i18n.rs");
    if let Some(list) = i18n_src.split("languages! {").nth(1)
        && let Some(block) = list.split("\n}").next()
    {
        let declared_tags: Vec<&str> = block
            .lines()
            .filter_map(|line| line.trim().strip_prefix("(\"")?.split('"').next())
            .collect();
        let disk_tags: Vec<&str> = catalogs.iter().map(|(tag, _)| tag.as_str()).collect();
        assert_eq!(
            declared_tags, disk_tags,
            "src/i18n.rs LANGUAGES order/set must match sorted locales/*.json files"
        );
    }

    let default_lang_index = catalogs
        .iter()
        .position(|(tag, _)| tag == "en-US")
        .expect("en-US catalog must exist");

    // Canonical key order: sorted by `category.leaf`.
    let canonical_keys: Vec<(String, String)> = catalogs[default_lang_index]
        .1
        .keys()
        .map(|full| {
            let (_, leaf) = full.split_once('.').expect("category.key format");
            (full.clone(), leaf.to_owned())
        })
        .collect();

    let num_langs = u16::try_from(catalogs.len()).expect("language count fits u16");
    let num_keys = u16::try_from(canonical_keys.len()).expect("key count fits u16");
    assert!(
        catalogs.len() <= 255,
        "LocaleId encodes index in u8 (max 255 catalogs)"
    );

    // Build deduplicated UTF-8 values blob and per-(lang, key) offset/len tables.
    let total_entries = catalogs.len() * canonical_keys.len();
    let mut values_blob: Vec<u8> = Vec::with_capacity(1_800_000);
    let mut dedup: HashMap<String, (u32, u16)> = HashMap::with_capacity(total_entries);
    let mut offsets: Vec<u32> = Vec::with_capacity(total_entries);
    let mut lens: Vec<u16> = Vec::with_capacity(total_entries);

    for (tag, flat) in &catalogs {
        assert_eq!(
            flat.len(),
            canonical_keys.len(),
            "{tag}: key count {} != en-US {}",
            flat.len(),
            canonical_keys.len()
        );
        for (full, _) in &canonical_keys {
            let value = flat
                .get(full)
                .unwrap_or_else(|| panic!("{tag}: missing key {full}"));
            let span = if let Some(&existing) = dedup.get(value) {
                existing
            } else {
                let off = u32::try_from(values_blob.len()).expect("values blob fits u32");
                let len = u16::try_from(value.len()).unwrap_or_else(|_| {
                    panic!(
                        "{tag}/{full}: value length {} exceeds u16::MAX",
                        value.len()
                    )
                });
                values_blob.extend_from_slice(value.as_bytes());
                dedup.insert(value.clone(), (off, len));
                (off, len)
            };
            offsets.push(span.0);
            lens.push(span.1);
        }
    }

    // Build shared keys blob (`category.leaf` once) + sorted full and leaf lookup records.
    let mut keys_blob: Vec<u8> = Vec::with_capacity(60_000);
    let mut full_records: Vec<(u32, u16, u16)> = Vec::with_capacity(canonical_keys.len());
    let mut leaf_records: Vec<(u32, u16, u16)> = Vec::with_capacity(canonical_keys.len());
    for (id, (full, leaf)) in canonical_keys.iter().enumerate() {
        let id = u16::try_from(id).expect("key id fits u16");
        let full_off = u32::try_from(keys_blob.len()).expect("keys blob fits u32");
        let full_len = u16::try_from(full.len()).expect("key name fits u16");
        keys_blob.extend_from_slice(full.as_bytes());
        let leaf_offset = full_off + u32::try_from(full.len() - leaf.len()).expect("fits u32");
        let leaf_len = u16::try_from(leaf.len()).expect("leaf name fits u16");
        full_records.push((full_off, full_len, id));
        leaf_records.push((leaf_offset, leaf_len, id));
    }
    full_records.sort_by(|a, b| {
        let sa = &keys_blob[a.0 as usize..(a.0 + u32::from(a.1)) as usize];
        let sb = &keys_blob[b.0 as usize..(b.0 + u32::from(b.1)) as usize];
        sa.cmp(sb)
    });
    leaf_records.sort_by(|a, b| {
        let sa = &keys_blob[a.0 as usize..(a.0 + u32::from(a.1)) as usize];
        let sb = &keys_blob[b.0 as usize..(b.0 + u32::from(b.1)) as usize];
        sa.cmp(sb)
    });

    // Pack binary file with 4-byte aligned sections where helpful.
    let header_len: usize = 44;
    let offsets_pos = header_len;
    let offsets_bytes = offsets.len() * 4;
    let lens_pos = offsets_pos + offsets_bytes;
    let lens_bytes = lens.len() * 2;
    let values_blob_pos = (lens_pos + lens_bytes + 3) & !3;
    let values_blob_len = values_blob.len();
    let full_keys_pos = (values_blob_pos + values_blob_len + 3) & !3;
    let full_keys_bytes = full_records.len() * 8;
    let leaf_keys_pos = full_keys_pos + full_keys_bytes;
    let leaf_keys_bytes = leaf_records.len() * 8;
    let keys_blob_pos = leaf_keys_pos + leaf_keys_bytes;
    let keys_blob_len = keys_blob.len();
    let total_size = keys_blob_pos + keys_blob_len;

    let mut bin = Vec::with_capacity(total_size);
    bin.extend_from_slice(b"OTL2");
    bin.extend_from_slice(&num_langs.to_le_bytes());
    bin.extend_from_slice(&num_keys.to_le_bytes());
    for field in [
        offsets_pos,
        lens_pos,
        values_blob_pos,
        values_blob_len,
        full_keys_pos,
        leaf_keys_pos,
        keys_blob_pos,
        keys_blob_len,
        default_lang_index,
    ] {
        bin.extend_from_slice(
            &u32::try_from(field)
                .expect("section fits u32")
                .to_le_bytes(),
        );
    }
    debug_assert_eq!(bin.len(), offsets_pos);
    for off in offsets {
        bin.extend_from_slice(&off.to_le_bytes());
    }
    debug_assert_eq!(bin.len(), lens_pos);
    for len in lens {
        bin.extend_from_slice(&len.to_le_bytes());
    }
    bin.resize(values_blob_pos, 0);
    bin.extend_from_slice(&values_blob);
    bin.resize(full_keys_pos, 0);
    for (off, len, id) in full_records {
        bin.extend_from_slice(&off.to_le_bytes());
        bin.extend_from_slice(&len.to_le_bytes());
        bin.extend_from_slice(&id.to_le_bytes());
    }
    debug_assert_eq!(bin.len(), leaf_keys_pos);
    for (off, len, id) in leaf_records {
        bin.extend_from_slice(&off.to_le_bytes());
        bin.extend_from_slice(&len.to_le_bytes());
        bin.extend_from_slice(&id.to_le_bytes());
    }
    debug_assert_eq!(bin.len(), keys_blob_pos);
    bin.extend_from_slice(&keys_blob);
    debug_assert_eq!(bin.len(), total_size);

    write_if_changed(&out_dir.join("catalogs.bin"), &bin);

    // Emit compact metadata + typed `Key` enum.
    let mut rs = String::with_capacity(64_000);
    rs.push_str("// Generated by crates/opentaskbar-core/build.rs — do not edit.\n");
    writeln!(rs, "pub const NUM_LANGS: usize = {num_langs};").expect("write");
    writeln!(rs, "pub const NUM_KEYS: usize = {num_keys};").expect("write");
    writeln!(
        rs,
        "pub const DEFAULT_LOCALE_INDEX: usize = {default_lang_index};"
    )
    .expect("write");
    rs.push_str("pub const LANG_TAGS: &[&str] = &[\n");
    for (tag, _) in &catalogs {
        writeln!(rs, "    \"{tag}\",").expect("write");
    }
    rs.push_str("];\n\n");
    rs.push_str("/// Compile-time verified translation key identifier.\n");
    rs.push_str("#[repr(u16)]\n");
    rs.push_str("#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]\n");
    rs.push_str("#[allow(non_camel_case_types)]\n");
    rs.push_str("pub enum Key {\n");
    for (id, (_, leaf)) in canonical_keys.iter().enumerate() {
        writeln!(rs, "    {leaf} = {id},").expect("write");
    }
    rs.push_str("}\n\n");
    rs.push_str("impl Key {\n");
    rs.push_str("    #[inline]\n");
    rs.push_str("    pub const fn id(self) -> usize {\n");
    rs.push_str("        self as usize\n");
    rs.push_str("    }\n");
    rs.push_str("}\n");

    write_if_changed(&out_dir.join("catalogs.rs"), rs.as_bytes());
}
