#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::let_underscore_must_use,
    clippy::let_underscore_untyped
)]

#[path = "../../../tools/native_helper_build.rs"]
mod native_helper_build;

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, SystemTime};

use native_helper_build::{
    COMPILER_ENV_VARS, IMAGE_FILE_MACHINE_AMD64, IMAGE_FILE_MACHINE_I386, compute_build_stamp,
    ensure_native_helper, is_output_up_to_date, pe_machine, pe_machine_from_bytes, sha256_hex,
    stamp_path, target_arch_spec,
};

static NEXT_TMP_ID: AtomicUsize = AtomicUsize::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(prefix: &str) -> Self {
        let id = NEXT_TMP_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "ot-native-helper-test-{prefix}-{}-{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create temp test dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn minimal_pe(machine: u16) -> Vec<u8> {
    let pe_offset: u32 = 0x80;
    let mut bytes = vec![0u8; pe_offset as usize + 6];
    bytes[0] = b'M';
    bytes[1] = b'Z';
    bytes[0x3C..0x40].copy_from_slice(&pe_offset.to_le_bytes());
    let off = pe_offset as usize;
    bytes[off..off + 4].copy_from_slice(b"PE\0\0");
    bytes[off + 4..off + 6].copy_from_slice(&machine.to_le_bytes());
    bytes
}

fn set_mtime(path: &Path, time: SystemTime) {
    let file = File::options().write(true).open(path).expect("open file");
    file.set_modified(time).expect("set file mtime");
}

#[test]
fn pe_machine_parses_x64_x86_and_rejects_invalid_headers() {
    assert_eq!(
        pe_machine_from_bytes(&minimal_pe(IMAGE_FILE_MACHINE_AMD64)),
        Some(IMAGE_FILE_MACHINE_AMD64)
    );
    assert_eq!(
        pe_machine_from_bytes(&minimal_pe(IMAGE_FILE_MACHINE_I386)),
        Some(IMAGE_FILE_MACHINE_I386)
    );
    assert_ne!(
        pe_machine_from_bytes(&minimal_pe(IMAGE_FILE_MACHINE_AMD64)),
        Some(IMAGE_FILE_MACHINE_I386)
    );

    // Truncated / non-MZ / bad PE signature / oversized e_lfanew overflow must all fail closed.
    assert_eq!(pe_machine_from_bytes(b""), None);
    assert_eq!(pe_machine_from_bytes(b"MZ"), None);

    let mut bad_mz = minimal_pe(IMAGE_FILE_MACHINE_AMD64);
    bad_mz[0] = b'X';
    assert_eq!(pe_machine_from_bytes(&bad_mz), None);

    let mut bad_pe = minimal_pe(IMAGE_FILE_MACHINE_AMD64);
    bad_pe[0x80] = b'N';
    assert_eq!(pe_machine_from_bytes(&bad_pe), None);

    let mut overflow_lfanew = vec![0u8; 0x80];
    overflow_lfanew[..2].copy_from_slice(b"MZ");
    overflow_lfanew[0x3C..0x40].copy_from_slice(&u32::MAX.to_le_bytes());
    assert_eq!(pe_machine_from_bytes(&overflow_lfanew), None);

    let mut near_overflow = vec![0u8; 0x80];
    near_overflow[..2].copy_from_slice(b"MZ");
    near_overflow[0x3C..0x40].copy_from_slice(&(u32::MAX - 2).to_le_bytes());
    assert_eq!(pe_machine_from_bytes(&near_overflow), None);
}

#[test]
fn target_arch_spec_maps_supported_architectures_only() {
    assert_eq!(
        target_arch_spec("x86_64"),
        Ok(("x64", IMAGE_FILE_MACHINE_AMD64))
    );
    assert_eq!(
        target_arch_spec("x86"),
        Ok(("x86", IMAGE_FILE_MACHINE_I386))
    );
    assert!(target_arch_spec("aarch64").is_err());
    assert!(target_arch_spec("").is_err());
}

#[test]
fn sha256_matches_nist_test_vectors() {
    assert_eq!(
        sha256_hex(b""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(
        sha256_hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(
        sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
        "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
    );
    // Block-padding boundaries: 55 bytes is the longest message fitting one block,
    // 56 forces a second padding block, 63/64 straddle an exact block.
    assert_eq!(
        sha256_hex(&b"a".repeat(55)),
        "9f4390f8d30c2dd92ec9f095b65e2b9ae9b0a925a5258e241c9f1e910f734318"
    );
    assert_eq!(
        sha256_hex(&b"a".repeat(56)),
        "b35439a4ac6f0948b6d6f9e3c6af0f5f590ce20f1bde7090ef7970686ec6738a"
    );
    assert_eq!(
        sha256_hex(&b"a".repeat(63)),
        "7d3e74a05d7db15bce4ad9ec0658ea98e3f06eeecf16b4c6fff2da457ddc2f34"
    );
    assert_eq!(
        sha256_hex(&b"a".repeat(64)),
        "ffe054fe7ae0cb6dc65c3af9b61d5209f439851db43d0ba5997337df154668eb"
    );
}

#[test]
fn up_to_date_check_validates_pe_mtimes_content_and_compiler_env() {
    let dir = TempDir::new("cache-rules");
    let source = dir.path().join("helper.c");
    let script = dir.path().join("build.ps1");
    let output = dir.path().join("Helper.exe");
    let stamp = stamp_path(&output);

    fs::write(&source, b"int main(void) { return 0; }\n").unwrap();
    fs::write(&script, b"# flags: -O2\n").unwrap();
    fs::write(&output, minimal_pe(IMAGE_FILE_MACHINE_AMD64)).unwrap();

    let t_inputs = SystemTime::now() - Duration::from_secs(120);
    let t_output = SystemTime::now() - Duration::from_secs(60);
    let t_newer = SystemTime::now();
    set_mtime(&source, t_inputs);
    set_mtime(&script, t_inputs);
    set_mtime(&output, t_output);

    let expected_stamp = compute_build_stamp(
        "x64",
        IMAGE_FILE_MACHINE_AMD64,
        &source,
        &script,
        "",
        "",
        "",
    )
    .unwrap();

    // Missing stamp -> must rebuild.
    assert!(!is_output_up_to_date(
        &output,
        IMAGE_FILE_MACHINE_AMD64,
        &source,
        &script,
        &expected_stamp
    ));

    // Matching stamp + PE + mtimes -> cache hit for x64.
    fs::write(&stamp, &expected_stamp).unwrap();
    assert!(is_output_up_to_date(
        &output,
        IMAGE_FILE_MACHINE_AMD64,
        &source,
        &script,
        &expected_stamp
    ));

    // Wrong PE machine (x64 binary checked for x86 target) -> must rebuild.
    assert!(!is_output_up_to_date(
        &output,
        IMAGE_FILE_MACHINE_I386,
        &source,
        &script,
        &expected_stamp
    ));

    // Touching C source -> output is older than source -> must rebuild.
    set_mtime(&source, t_newer);
    assert!(!is_output_up_to_date(
        &output,
        IMAGE_FILE_MACHINE_AMD64,
        &source,
        &script,
        &expected_stamp
    ));
    set_mtime(&source, t_inputs);
    assert!(is_output_up_to_date(
        &output,
        IMAGE_FILE_MACHINE_AMD64,
        &source,
        &script,
        &expected_stamp
    ));

    // Touching build.ps1 -> output is older than script -> must rebuild.
    set_mtime(&script, t_newer);
    assert!(!is_output_up_to_date(
        &output,
        IMAGE_FILE_MACHINE_AMD64,
        &source,
        &script,
        &expected_stamp
    ));
    set_mtime(&script, t_inputs);
    assert!(is_output_up_to_date(
        &output,
        IMAGE_FILE_MACHINE_AMD64,
        &source,
        &script,
        &expected_stamp
    ));

    // Editing C source content with a backdated mtime -> stamp mismatch -> must rebuild.
    fs::write(&source, b"/* edited */ int main(void) { return 0; }\n").unwrap();
    set_mtime(&source, t_inputs);
    let updated_source_stamp = compute_build_stamp(
        "x64",
        IMAGE_FILE_MACHINE_AMD64,
        &source,
        &script,
        "",
        "",
        "",
    )
    .unwrap();
    assert_ne!(updated_source_stamp, expected_stamp);
    assert!(!is_output_up_to_date(
        &output,
        IMAGE_FILE_MACHINE_AMD64,
        &source,
        &script,
        &updated_source_stamp
    ));

    // Editing build.ps1 flags with a backdated mtime -> stamp mismatch -> must rebuild.
    fs::write(&source, b"int main(void) { return 0; }\n").unwrap();
    set_mtime(&source, t_inputs);
    fs::write(&script, b"# flags: -O2 -Wall\n").unwrap();
    set_mtime(&script, t_inputs);
    let updated_script_stamp = compute_build_stamp(
        "x64",
        IMAGE_FILE_MACHINE_AMD64,
        &source,
        &script,
        "",
        "",
        "",
    )
    .unwrap();
    assert_ne!(updated_script_stamp, expected_stamp);
    assert!(!is_output_up_to_date(
        &output,
        IMAGE_FILE_MACHINE_AMD64,
        &source,
        &script,
        &updated_script_stamp
    ));

    // Changing MSVC compiler env flag (`CL`, `_CL_`, or `LINK`) -> stamp mismatch -> must rebuild.
    fs::write(&script, b"# flags: -O2\n").unwrap();
    set_mtime(&script, t_inputs);
    let env_changed_stamp = compute_build_stamp(
        "x64",
        IMAGE_FILE_MACHINE_AMD64,
        &source,
        &script,
        "/DTEST_FLAG=1",
        "",
        "",
    )
    .unwrap();
    assert_ne!(env_changed_stamp, expected_stamp);
    assert!(!is_output_up_to_date(
        &output,
        IMAGE_FILE_MACHINE_AMD64,
        &source,
        &script,
        &env_changed_stamp
    ));

    // Valid x86 binary with x86 stamp -> cache hit for x86, miss for x64.
    fs::write(&output, minimal_pe(IMAGE_FILE_MACHINE_I386)).unwrap();
    set_mtime(&output, t_output);
    let x86_stamp =
        compute_build_stamp("x86", IMAGE_FILE_MACHINE_I386, &source, &script, "", "", "").unwrap();
    fs::write(&stamp, &x86_stamp).unwrap();
    assert!(is_output_up_to_date(
        &output,
        IMAGE_FILE_MACHINE_I386,
        &source,
        &script,
        &x86_stamp
    ));
    assert!(!is_output_up_to_date(
        &output,
        IMAGE_FILE_MACHINE_AMD64,
        &source,
        &script,
        &x86_stamp
    ));
    assert_eq!(pe_machine(&output), Some(IMAGE_FILE_MACHINE_I386));
}

#[test]
fn ensure_native_helper_short_circuits_without_spawning_powershell_on_cache_hit() {
    let dir = TempDir::new("short-circuit");
    let source = dir.path().join("helper.c");
    // If PowerShell were invoked, this script would immediately fail with exit 42.
    let script = dir.path().join("build.ps1");
    let output_dir = dir.path().join("out");
    fs::create_dir_all(&output_dir).unwrap();
    let output = output_dir.join("FakeHelper.exe");
    let stamp = stamp_path(&output);

    fs::write(&source, b"int main(void) { return 0; }\n").unwrap();
    fs::write(&script, b"exit 42\n").unwrap();
    fs::write(&output, minimal_pe(IMAGE_FILE_MACHINE_AMD64)).unwrap();

    let t_inputs = SystemTime::now() - Duration::from_secs(120);
    let t_output = SystemTime::now() - Duration::from_secs(60);
    set_mtime(&source, t_inputs);
    set_mtime(&script, t_inputs);
    set_mtime(&output, t_output);

    let env_cl = std::env::var("CL").unwrap_or_default();
    let env_cl_post = std::env::var("_CL_").unwrap_or_default();
    let env_link = std::env::var("LINK").unwrap_or_default();
    let expected_stamp = compute_build_stamp(
        "x64",
        IMAGE_FILE_MACHINE_AMD64,
        &source,
        &script,
        &env_cl,
        &env_cl_post,
        &env_link,
    )
    .unwrap();
    fs::write(&stamp, expected_stamp).unwrap();

    let resolved = ensure_native_helper(
        "test-helper",
        "x86_64",
        &script,
        &source,
        &output_dir,
        "FakeHelper.exe",
    )
    .expect("cache hit must succeed without invoking failing build.ps1");
    assert_eq!(resolved, output);
}

#[cfg(windows)]
#[test]
fn ensure_native_helper_rejects_pe_machine_mismatch_for_x64_and_x86() {
    for (target_arch, wrong_machine, expected_hex, got_hex) in [
        ("x86_64", IMAGE_FILE_MACHINE_I386, "0x8664", "0x014C"),
        ("x86", IMAGE_FILE_MACHINE_AMD64, "0x014C", "0x8664"),
    ] {
        let dir = TempDir::new(&format!("pe-mismatch-{target_arch}"));
        let source = dir.path().join("helper.c");
        let script = dir.path().join("build.ps1");
        let output_dir = dir.path().join("out");
        fs::create_dir_all(&output_dir).unwrap();
        let output = output_dir.join("FakeHelper.exe");

        fs::write(&source, b"int main(void) { return 0; }\n").unwrap();
        // Script succeeds (exit 0) without replacing the wrong-arch binary.
        fs::write(
            &script,
            b"param($Architecture, $OutputDir, [switch]$NoFallback)\nexit 0\n",
        )
        .unwrap();
        fs::write(&output, minimal_pe(wrong_machine)).unwrap();

        let err = ensure_native_helper(
            "test-helper",
            target_arch,
            &script,
            &source,
            &output_dir,
            "FakeHelper.exe",
        )
        .expect_err("wrong PE machine must fail the build");
        assert!(
            err.contains("PE machine mismatch")
                && err.contains(expected_hex)
                && err.contains(got_hex),
            "unexpected error for {target_arch}: {err}"
        );
    }
}

#[cfg(windows)]
#[test]
fn ensure_native_helper_fails_closed_when_build_script_leaves_no_matching_stamp() {
    let dir = TempDir::new("stale-stamp");
    let source = dir.path().join("helper.c");
    let script = dir.path().join("build.ps1");
    let output_dir = dir.path().join("out");
    fs::create_dir_all(&output_dir).unwrap();
    let output = output_dir.join("FakeHelper.exe");
    let stamp = stamp_path(&output);

    fs::write(&source, b"int main(void) { return 0; }\n").unwrap();
    // Simulates a silent compile failure: exit 0, existing same-arch EXE untouched, no stamp.
    fs::write(
        &script,
        b"param($Architecture, $OutputDir, [switch]$NoFallback)\nexit 0\n",
    )
    .unwrap();
    fs::write(&output, minimal_pe(IMAGE_FILE_MACHINE_AMD64)).unwrap();

    let err = ensure_native_helper(
        "test-helper",
        "x86_64",
        &script,
        &source,
        &output_dir,
        "FakeHelper.exe",
    )
    .expect_err("missing stamp must fail closed");
    assert!(
        err.contains("stamp missing") && !err.contains("PE machine mismatch"),
        "unexpected error: {err}"
    );

    // A stale stamp from an earlier build must fail closed as well.
    fs::write(&stamp, b"schema=1\nstale\n").unwrap();
    let err = ensure_native_helper(
        "test-helper",
        "x86_64",
        &script,
        &source,
        &output_dir,
        "FakeHelper.exe",
    )
    .expect_err("mismatched stamp must fail closed");
    assert!(err.contains("stamp mismatch"), "unexpected error: {err}");
}

#[cfg(windows)]
#[test]
fn powershell_build_stamp_matches_rust_stamp_byte_for_byte() {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let tools = manifest_dir.join("../../tools");
    let dir = TempDir::new("stamp-parity");

    // Loads only the stamp helper functions from a build script (it cannot be dot-sourced:
    // it has mandatory parameters and builds at top level), then writes Get-BuildStamp's
    // result exactly like the script does.
    let driver = dir.path().join("driver.ps1");
    fs::write(
        &driver,
        "param($ScriptFile, $Arch, $Machine, $Source, $BuildScript, $Out)\n\
         $ErrorActionPreference = 'Stop'\n\
         $ast = [System.Management.Automation.Language.Parser]::ParseFile($ScriptFile, [ref]$null, [ref]$null)\n\
         $wanted = @('Get-Sha256Hex', 'Get-FileSha256Hex', 'Get-BuildStamp')\n\
         $funcs = $ast.FindAll({ param($n) ($n -is [System.Management.Automation.Language.FunctionDefinitionAst]) -and ($wanted -contains $n.Name) }, $true)\n\
         if (@($funcs).Count -ne 3) { throw 'stamp helper functions not found' }\n\
         foreach ($f in $funcs) { . ([scriptblock]::Create($f.Extent.Text)) }\n\
         $stamp = Get-BuildStamp -Arch $Arch -ExpectedMachine ([uint16]$Machine) -SourcePath $Source -BuildScriptPath $BuildScript\n\
         [System.IO.File]::WriteAllText($Out, $stamp, [System.Text.UTF8Encoding]::new($false))\n",
    )
    .unwrap();

    let env_cases: [[Option<&str>; 3]; 2] = [
        [None, None, None],
        [Some("/DFOO=1 /W4"), Some("/Zi"), Some("/DEBUG")],
    ];

    for (helper, source_name) in [("watchdog", "watchdog.c"), ("updater", "updater.c")] {
        let script = tools.join(helper).join("build.ps1");
        let source = tools.join(helper).join(source_name);
        for (arch, machine) in [
            ("x64", IMAGE_FILE_MACHINE_AMD64),
            ("x86", IMAGE_FILE_MACHINE_I386),
        ] {
            for env_case in env_cases {
                let out = dir.path().join(format!("{helper}-{arch}.stamp"));
                let _ = fs::remove_file(&out);
                let mut command = std::process::Command::new("powershell.exe");
                command
                    .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
                    .arg(&driver)
                    .arg(&script)
                    .arg(arch)
                    .arg(machine.to_string())
                    .arg(&source)
                    .arg(&script)
                    .arg(&out);
                for (name, value) in COMPILER_ENV_VARS.iter().zip(env_case) {
                    match value {
                        Some(value) => command.env(name, value),
                        None => command.env_remove(name),
                    };
                }
                let output = command.output().expect("run powershell.exe");
                assert!(
                    output.status.success(),
                    "{helper}/{arch}: {}",
                    String::from_utf8_lossy(&output.stderr)
                );

                let powershell_stamp = fs::read(&out).expect("read PowerShell stamp");
                let rust_stamp = compute_build_stamp(
                    arch,
                    machine,
                    &source,
                    &script,
                    env_case[0].unwrap_or(""),
                    env_case[1].unwrap_or(""),
                    env_case[2].unwrap_or(""),
                )
                .unwrap();
                assert!(
                    !powershell_stamp.starts_with(&[0xEF, 0xBB, 0xBF]),
                    "{helper}/{arch}: PowerShell stamp must not have a UTF-8 BOM"
                );
                assert!(
                    !powershell_stamp.contains(&b'\r'),
                    "{helper}/{arch}: PowerShell stamp must be LF-only"
                );
                assert_eq!(
                    powershell_stamp,
                    rust_stamp.as_bytes(),
                    "{helper}/{arch}: Rust and PowerShell stamps diverged"
                );
            }
        }
    }
}

#[test]
fn build_scripts_never_force_rebuilds_and_preserve_nofallback() {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let repo_root = manifest_dir.join("../..");

    let shell_build = fs::read_to_string(repo_root.join("crates/opentaskbar-shell/build.rs"))
        .expect("read shell build.rs");
    let app_build = fs::read_to_string(repo_root.join("crates/opentaskbar-app/build.rs"))
        .expect("read app build.rs");
    let shared_helper = fs::read_to_string(repo_root.join("tools/native_helper_build.rs"))
        .expect("read shared native_helper_build.rs");
    let watchdog_ps1 = fs::read_to_string(repo_root.join("tools/watchdog/build.ps1"))
        .expect("read watchdog build.ps1");
    let updater_ps1 = fs::read_to_string(repo_root.join("tools/updater/build.ps1"))
        .expect("read updater build.ps1");

    for (name, text) in [
        ("opentaskbar-shell/build.rs", &shell_build),
        ("opentaskbar-app/build.rs", &app_build),
        ("tools/native_helper_build.rs", &shared_helper),
    ] {
        assert!(
            !text.contains("\"-Force\""),
            "{name} must not pass -Force to native helper build scripts"
        );
    }
    assert_eq!(COMPILER_ENV_VARS, ["CL", "_CL_", "LINK"]);
    assert!(
        shared_helper.contains("\"-NoFallback\""),
        "tools/native_helper_build.rs must preserve -NoFallback"
    );

    for (name, text) in [
        ("tools/watchdog/build.ps1", &watchdog_ps1),
        ("tools/updater/build.ps1", &updater_ps1),
    ] {
        assert!(
            text.contains("$PSCommandPath"),
            "{name} must include $PSCommandPath in up-to-date checks"
        );
        assert!(
            text.contains("Test-OutputUpToDate"),
            "{name} must use Test-OutputUpToDate"
        );
        assert!(
            text.contains("[switch]$NoFallback"),
            "{name} must preserve -NoFallback switch"
        );
    }
}
