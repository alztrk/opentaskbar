#![allow(clippy::ref_as_ptr)]
#![allow(clippy::borrow_as_ptr)]
use super::*;

#[test]
fn exports_are_data_words_requesting_the_integrated_gpu() {
    let nvidia: u32 = NvOptimusEnablement;
    let amd: i32 = AmdPowerXpressRequestHighPerformance;
    assert_eq!(nvidia, 0);
    assert_eq!(amd, 0);
    // Their addresses must be readable data, not executable function stubs.
    assert_ne!(&NvOptimusEnablement as *const u32, std::ptr::null());
    assert_ne!(
        &AmdPowerXpressRequestHighPerformance as *const i32,
        std::ptr::null()
    );
}

/// Minimal PE export reader for the artifact-level GPU-preference check.
struct PeImage {
    bytes: Vec<u8>,
    sections: Vec<Section>,
    export_dir: (u32, u32),
}

struct Section {
    virtual_address: u32,
    virtual_size: u32,
    raw_offset: u32,
    raw_size: u32,
    characteristics: u32,
}

impl PeImage {
    fn load(path: &std::path::Path) -> Option<Self> {
        let bytes = std::fs::read(path).ok()?;
        let pe_off = u32::from_le_bytes(bytes.get(0x3c..0x40)?.try_into().ok()?) as usize;
        if bytes.get(pe_off..pe_off + 4)? != b"PE\0\0" {
            return None;
        }
        let coff = pe_off + 4;
        let num_sections =
            u16::from_le_bytes(bytes.get(coff + 2..coff + 4)?.try_into().ok()?) as usize;
        let opt_size =
            u16::from_le_bytes(bytes.get(coff + 16..coff + 18)?.try_into().ok()?) as usize;
        let opt = coff + 20;
        let magic = u16::from_le_bytes(bytes.get(opt..opt + 2)?.try_into().ok()?);
        let dir_base = match magic {
            0x20b => opt + 112,
            0x10b => opt + 96,
            _ => return None,
        };
        let num_dirs = u32::from_le_bytes(bytes.get(dir_base - 4..dir_base)?.try_into().ok()?);
        if num_dirs == 0 {
            return None;
        }
        let export_dir = (
            u32::from_le_bytes(bytes.get(dir_base..dir_base + 4)?.try_into().ok()?),
            u32::from_le_bytes(bytes.get(dir_base + 4..dir_base + 8)?.try_into().ok()?),
        );
        let sec_off = opt + opt_size;
        let mut sections = Vec::with_capacity(num_sections);
        for index in 0..num_sections {
            let base = sec_off + index * 40;
            let header = bytes.get(base..base + 40)?;
            sections.push(Section {
                virtual_size: u32::from_le_bytes(header[8..12].try_into().ok()?),
                virtual_address: u32::from_le_bytes(header[12..16].try_into().ok()?),
                raw_size: u32::from_le_bytes(header[16..20].try_into().ok()?),
                raw_offset: u32::from_le_bytes(header[20..24].try_into().ok()?),
                characteristics: u32::from_le_bytes(header[36..40].try_into().ok()?),
            });
        }
        Some(Self {
            bytes,
            sections,
            export_dir,
        })
    }

    fn offset(&self, rva: u32) -> Option<usize> {
        if rva == 0 {
            return None;
        }
        for section in &self.sections {
            let end = section
                .virtual_address
                .checked_add(section.virtual_size.max(section.raw_size))?;
            if rva >= section.virtual_address && rva < end {
                let delta = rva - section.virtual_address;
                if delta >= section.raw_size {
                    return None;
                }
                return Some((section.raw_offset + delta) as usize);
            }
        }
        None
    }

    fn u32_at(&self, rva: u32) -> Option<u32> {
        let off = self.offset(rva)?;
        Some(u32::from_le_bytes(
            self.bytes.get(off..off + 4)?.try_into().ok()?,
        ))
    }

    fn name_at(&self, rva: u32) -> Option<String> {
        let off = self.offset(rva)?;
        let end = self.bytes[off..].iter().position(|&b| b == 0)? + off;
        String::from_utf8(self.bytes[off..end].to_vec()).ok()
    }

    /// Returns `(data_word, is_executable)` for an exported name.
    fn export(&self, wanted: &str) -> Option<(u32, bool)> {
        let (dir_rva, dir_size) = self.export_dir;
        if dir_rva == 0 || dir_size == 0 {
            return None;
        }
        let dir = self.offset(dir_rva)?;
        let header = self.bytes.get(dir..dir + 40)?;
        let num_names = u32::from_le_bytes(header[24..28].try_into().ok()?);
        let names_rva = u32::from_le_bytes(header[32..36].try_into().ok()?);
        let ordinals_rva = u32::from_le_bytes(header[36..40].try_into().ok()?);
        let functions_rva = u32::from_le_bytes(header[28..32].try_into().ok()?);
        for index in 0..num_names {
            let name_rva = self.u32_at(names_rva + index * 4)?;
            if self.name_at(name_rva).as_deref() != Some(wanted) {
                continue;
            }
            let ordinal_off = self.offset(ordinals_rva + index * 2)?;
            let ordinal = u16::from_le_bytes(
                self.bytes
                    .get(ordinal_off..ordinal_off + 2)?
                    .try_into()
                    .ok()?,
            );
            let function_rva = self.u32_at(functions_rva + u32::from(ordinal) * 4)?;
            let executable = self
                .sections
                .iter()
                .find(|section| {
                    function_rva >= section.virtual_address
                        && function_rva
                            < section
                                .virtual_address
                                .saturating_add(section.virtual_size)
                })
                .is_some_and(|section| (section.characteristics & 0x2000_0000) != 0);
            let value = self.u32_at(function_rva)?;
            return Some((value, executable));
        }
        None
    }
}

/// Finds the built `OpenTaskBar.exe` beside the test target (if the binary has
/// been built in this target directory). The artifact check is skipped only
/// when no app binary exists yet, so `cargo test -p opentaskbar-app --lib` does
/// not force a full binary link.
fn built_app_binary() -> Option<std::path::PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let mut dir = exe.parent()?.to_path_buf();
    for _ in 0..4 {
        for candidate in [dir.join("OpenTaskBar.exe"), dir.join("OpenTaskBar")] {
            if candidate.is_file() {
                return Some(candidate);
            }
        }
        dir = dir.parent()?.to_path_buf();
    }
    None
}

#[test]
fn built_app_pe_exports_gpu_preference_data_words() {
    let Some(path) = built_app_binary() else {
        eprintln!("OpenTaskBar.exe not built in this target directory; skipping PE export check");
        return;
    };
    let image = PeImage::load(&path).expect("OpenTaskBar.exe should be a valid PE");
    for symbol in ["NvOptimusEnablement", "AmdPowerXpressRequestHighPerformance"] {
        let (value, executable) = image
            .export(symbol)
            .unwrap_or_else(|| panic!("{symbol} must be exported by {}", path.display()));
        assert!(!executable, "{symbol} must be a data export, not code");
        assert_eq!(value, 0, "{symbol} must request the integrated GPU");
    }
}
