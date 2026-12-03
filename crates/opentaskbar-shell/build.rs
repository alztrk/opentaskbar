//! Compiles the native Win32 watchdog helper for the *exact* target architecture.
//!
//! The C watchdog is embedded into the shell crate with `include_bytes!`, so an
//! x86 Rust build must never silently embed the checked-in x64 binary. The build
//! script verifies whether the architecture-specific binary in `OUT_DIR` is
//! already up to date (matching PE machine, mtimes newer than both C source and
//! `tools/watchdog/build.ps1`, and matching input/env stamp), otherwise invokes
//! `tools/watchdog/build.ps1 -NoFallback`, re-verifies its PE machine type, and
//! exports the path as `OT_WATCHDOG_EXE` for `watchdog.rs`.

// Build-time failures are intentional configuration/toolchain errors: abort the
// build with a clear message instead of shipping a wrong-architecture binary.
#![allow(clippy::expect_used, clippy::panic)]

#[path = "../../tools/native_helper_build.rs"]
mod native_helper_build;

use std::env;
use std::path::PathBuf;

fn main() {
    // `powershell.exe` is a host tool; cross-compiling the native watchdog from
    // a non-Windows host is not supported. Fail with a clear reason instead of
    // a confusing "program not found" error.
    const {
        assert!(
            cfg!(windows),
            "opentaskbar-shell's native watchdog is built by tools/watchdog/build.ps1 \
             and requires a Windows build host"
        );
    };
    let target_arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let script = manifest_dir.join("../../tools/watchdog/build.ps1");
    // std::path::absolute (unlike canonicalize) does not add a `\\?\` prefix,
    // which powershell.exe -File would otherwise fail to resolve ($PSScriptRoot).
    let script = std::path::absolute(&script)
        .unwrap_or_else(|e| panic!("Bad watchdog build script path {}: {e}", script.display()));
    let source = std::path::absolute(manifest_dir.join("../../tools/watchdog/watchdog.c"))
        .expect("Bad watchdog source path");

    println!("cargo:rerun-if-changed={}", source.to_string_lossy());
    println!("cargo:rerun-if-changed={}", script.to_string_lossy());
    for var in native_helper_build::COMPILER_ENV_VARS {
        println!("cargo:rerun-if-env-changed={var}");
    }

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let output_dir = out_dir.join("watchdog");
    let watchdog = native_helper_build::ensure_native_helper(
        "watchdog",
        &target_arch,
        &script,
        &source,
        &output_dir,
        "OpenTaskbarWatchdog.exe",
    )
    .unwrap_or_else(|err| panic!("{err}"));

    println!(
        "cargo:rustc-env=OT_WATCHDOG_EXE={}",
        watchdog.to_string_lossy()
    );
}
