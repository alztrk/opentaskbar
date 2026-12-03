//! Shared build-script logic for the native Win32 C helpers (`OpenTaskbarWatchdog.exe`
//! and `OpenTaskbarUpdater.exe`).
//!
//! Included via `#[path]` from `crates/opentaskbar-shell/build.rs`,
//! `crates/opentaskbar-app/build.rs`, and unit tests so that both build scripts
//! share one tested implementation without adding external build-dependencies.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// PE COFF machine constants (`WinNT.h` `IMAGE_FILE_MACHINE_*`).
pub const IMAGE_FILE_MACHINE_I386: u16 = 0x014C;
pub const IMAGE_FILE_MACHINE_AMD64: u16 = 0x8664;

/// Environment variables that influence MSVC/linker compilation flags.
pub const COMPILER_ENV_VARS: [&str; 3] = ["CL", "_CL_", "LINK"];

/// Maps a Cargo `CARGO_CFG_TARGET_ARCH` value to the helper script's
/// `-Architecture` flag and expected PE COFF machine constant.
pub fn target_arch_spec(target_arch: &str) -> Result<(&'static str, u16), String> {
    match target_arch {
        "x86_64" => Ok(("x64", IMAGE_FILE_MACHINE_AMD64)),
        "x86" => Ok(("x86", IMAGE_FILE_MACHINE_I386)),
        other => Err(format!(
            "No native helper build rule for target architecture `{other}`"
        )),
    }
}

/// Parses the PE COFF machine field (`IMAGE_FILE_HEADER.Machine`) from raw bytes.
///
/// Fails closed (`None`) on truncated inputs, missing `MZ`/`PE\0\0` signatures,
/// or corrupt/oversized `e_lfanew` offsets.
pub fn pe_machine_from_bytes(bytes: &[u8]) -> Option<u16> {
    if bytes.len() < 0x40 || &bytes[..2] != b"MZ" {
        return None;
    }
    let offset = u32::from_le_bytes(bytes[0x3C..0x40].try_into().ok()?) as usize;
    // Checked arithmetic: a corrupt/oversized e_lfanew must fail closed on any
    // host pointer width instead of wrapping and panicking while slicing.
    let pe_end = offset.checked_add(4)?;
    let machine_end = offset.checked_add(6)?;
    if machine_end > bytes.len() || &bytes[offset..pe_end] != b"PE\0\0" {
        return None;
    }
    Some(u16::from_le_bytes(
        bytes[pe_end..machine_end].try_into().ok()?,
    ))
}

/// Reads a file from disk and parses its PE COFF machine type.
pub fn pe_machine(path: &Path) -> Option<u16> {
    let bytes = fs::read(path).ok()?;
    pe_machine_from_bytes(&bytes)
}

/// Returns the sidecar stamp file path for a compiled helper executable.
pub fn stamp_path(output: &Path) -> PathBuf {
    let mut path = output.as_os_str().to_os_string();
    path.push(".stamp");
    PathBuf::from(path)
}

/// Pure-Rust FIPS 180-4 SHA-256 digest encoded as lowercase hex.
///
/// Used so build scripts can fingerprint C sources, PowerShell build scripts,
/// and compiler environment variables with zero extra build-dependencies.
pub fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428A_2F98,
        0x7137_4491,
        0xB5C0_FBCF,
        0xE9B5_DBA5,
        0x3956_C25B,
        0x59F1_11F1,
        0x923F_82A4,
        0xAB1C_5ED5,
        0xD807_AA98,
        0x1283_5B01,
        0x2431_85BE,
        0x550C_7DC3,
        0x72BE_5D74,
        0x80DE_B1FE,
        0x9BDC_06A7,
        0xC19B_F174,
        0xE49B_69C1,
        0xEFBE_4786,
        0x0FC1_9DC6,
        0x240C_A1CC,
        0x2DE9_2C6F,
        0x4A74_84AA,
        0x5CB0_A9DC,
        0x76F9_88DA,
        0x983E_5152,
        0xA831_C66D,
        0xB003_27C8,
        0xBF59_7FC7,
        0xC6E0_0BF3,
        0xD5A7_9147,
        0x06CA_6351,
        0x1429_2967,
        0x27B7_0A85,
        0x2E1B_2138,
        0x4D2C_6DFC,
        0x5338_0D13,
        0x650A_7354,
        0x766A_0ABB,
        0x81C2_C92E,
        0x9272_2C85,
        0xA2BF_E8A1,
        0xA81A_664B,
        0xC24B_8B70,
        0xC76C_51A3,
        0xD192_E819,
        0xD699_0624,
        0xF40E_3585,
        0x106A_A070,
        0x19A4_C116,
        0x1E37_6C08,
        0x2748_774C,
        0x34B0_BCB5,
        0x391C_0CB3,
        0x4ED8_AA4A,
        0x5B9C_CA4F,
        0x682E_6FF3,
        0x748F_82EE,
        0x78A5_636F,
        0x84C8_7814,
        0x8CC7_0208,
        0x90BE_FFFA,
        0xA450_6CEB,
        0xBEF9_A3F7,
        0xC671_78F2,
    ];

    let mut state: [u32; 8] = [
        0x6A09_E667,
        0xBB67_AE85,
        0x3C6E_F372,
        0xA54F_F53A,
        0x510E_527F,
        0x9B05_688C,
        0x1F83_D9AB,
        0x5BE0_CD19,
    ];

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded = Vec::with_capacity((data.len() + 9).div_ceil(64) * 64);
    padded.extend_from_slice(data);
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    let mut w = [0u32; 64];
    for chunk in padded.as_chunks::<64>().0 {
        for (index, word) in w[..16].iter_mut().enumerate() {
            let start = index * 4;
            *word = u32::from_be_bytes([
                chunk[start],
                chunk[start + 1],
                chunk[start + 2],
                chunk[start + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = state;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        for (slot, delta) in state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
            *slot = slot.wrapping_add(delta);
        }
    }

    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut hex = String::with_capacity(64);
    for word in state {
        for byte in word.to_be_bytes() {
            hex.push(char::from(HEX[usize::from(byte >> 4)]));
            hex.push(char::from(HEX[usize::from(byte & 0x0F)]));
        }
    }
    hex
}

/// Computes the deterministic input stamp expected to match the sidecar `.stamp`
/// written by `tools/{watchdog,updater}/build.ps1`.
pub fn compute_build_stamp(
    arch: &str,
    expected_machine: u16,
    source: &Path,
    script: &Path,
    env_cl: &str,
    env_cl_post: &str,
    env_link: &str,
) -> Option<String> {
    let source_bytes = fs::read(source).ok()?;
    let script_bytes = fs::read(script).ok()?;
    let source_hash = sha256_hex(&source_bytes);
    let script_hash = sha256_hex(&script_bytes);
    let env_payload = format!("{env_cl}\0{env_cl_post}\0{env_link}");
    let env_hash = sha256_hex(env_payload.as_bytes());
    Some(format!(
        "schema=1\n\
         arch={arch}\n\
         machine=0x{expected_machine:04X}\n\
         source_sha256={source_hash}\n\
         script_sha256={script_hash}\n\
         env_sha256={env_hash}\n"
    ))
}

/// Convenience wrapper reading `CL`, `_CL_`, and `LINK` from the current process environment.
pub fn compute_build_stamp_from_env(
    arch: &str,
    expected_machine: u16,
    source: &Path,
    script: &Path,
) -> Option<String> {
    let env_cl = env::var("CL").unwrap_or_default();
    let env_cl_post = env::var("_CL_").unwrap_or_default();
    let env_link = env::var("LINK").unwrap_or_default();
    compute_build_stamp(
        arch,
        expected_machine,
        source,
        script,
        &env_cl,
        &env_cl_post,
        &env_link,
    )
}

/// Checks whether a previously compiled helper executable is completely up to date.
///
/// Requires ALL of:
/// 1. `output` exists and has the exact expected PE COFF machine type.
/// 2. `output`'s modification time is `>=` both `source` and `script`.
/// 3. The sidecar `.stamp` file exists and matches `expected_stamp` byte-for-byte
///    (catching content changes even when timestamps are backdated or restored
///    from a CI cache, as well as compiler environment flag changes).
pub fn is_output_up_to_date(
    output: &Path,
    expected_machine: u16,
    source: &Path,
    script: &Path,
    expected_stamp: &str,
) -> bool {
    if !output.is_file() || pe_machine(output) != Some(expected_machine) {
        return false;
    }
    let Ok(output_mtime) = fs::metadata(output).and_then(|meta| meta.modified()) else {
        return false;
    };
    for input in [source, script] {
        let Ok(input_mtime) = fs::metadata(input).and_then(|meta| meta.modified()) else {
            return false;
        };
        if output_mtime < input_mtime {
            return false;
        }
    }
    let stamp = stamp_path(output);
    fs::read_to_string(stamp).is_ok_and(|actual| actual == expected_stamp)
}

/// Ensures the native helper executable in `output_dir` is built and matches
/// `target_arch`.
///
/// Short-circuits before spawning `powershell.exe` when the cached executable
/// already exists, matches the exact expected PE machine, is newer than both
/// the C source and PowerShell helper script, and has a matching input stamp.
/// Otherwise invokes the PowerShell script without `-Force` and with
/// `-NoFallback`, then re-verifies the resulting PE machine header.
pub fn ensure_native_helper(
    label: &str,
    target_arch: &str,
    script: &Path,
    source: &Path,
    output_dir: &Path,
    exe_name: &str,
) -> Result<PathBuf, String> {
    let (arch, expected_machine) = target_arch_spec(target_arch)?;
    if !script.is_file() {
        return Err(format!(
            "Missing {label} build script: {}",
            script.display()
        ));
    }
    if !source.is_file() {
        return Err(format!("Missing {label} C source: {}", source.display()));
    }

    fs::create_dir_all(output_dir).map_err(|err| {
        format!(
            "could not create {label} OUT_DIR {}: {err}",
            output_dir.display()
        )
    })?;
    let output = output_dir.join(exe_name);

    let expected_stamp = compute_build_stamp_from_env(arch, expected_machine, source, script)
        .ok_or_else(|| {
            format!(
                "could not compute {label} build stamp from {} and {}",
                source.display(),
                script.display()
            )
        })?;

    if !is_output_up_to_date(&output, expected_machine, source, script, &expected_stamp) {
        // -NoFallback is deliberate: an x86 build with no 32-bit toolchain must
        // fail here rather than embed a WOW64 x64 binary.
        let status = Command::new("powershell.exe")
            .arg("-NoProfile")
            .arg("-ExecutionPolicy")
            .arg("Bypass")
            .arg("-File")
            .arg(script)
            .arg("-Architecture")
            .arg(arch)
            .arg("-OutputDir")
            .arg(output_dir)
            .arg("-NoFallback")
            .status()
            .map_err(|err| format!("Could not start {label} build script: {err}"))?;
        if !status.success() {
            return Err(format!(
                "{} -Architecture {arch} -NoFallback failed for {target_arch}",
                script.display()
            ));
        }
    }

    let actual = pe_machine(&output).unwrap_or(0);
    if actual != expected_machine {
        return Err(format!(
            "{label} PE machine mismatch: expected 0x{expected_machine:04X}, \
             got 0x{actual:04X} at {}",
            output.display()
        ));
    }

    // A successful build script always writes the sidecar stamp (we pass -NoFallback, so
    // the stamp-less WOW64 fallback is unreachable). A missing or different stamp means the
    // build script exited 0 without producing a fresh binary, so a stale EXE could be embedded.
    let stamp = stamp_path(&output);
    match fs::read_to_string(&stamp) {
        Ok(actual) if actual == expected_stamp => {}
        Ok(_) => {
            return Err(format!(
                "{label} build stamp mismatch at {}: the build script exited successfully \
                 but did not write the expected stamp; refusing to use a possibly stale binary",
                stamp.display()
            ));
        }
        Err(err) => {
            return Err(format!(
                "{label} build stamp missing at {} ({err}): the build script exited successfully \
                 but did not write a stamp; refusing to use a possibly stale binary",
                stamp.display()
            ));
        }
    }

    Ok(output)
}
