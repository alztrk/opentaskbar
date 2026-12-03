// Build-time failures are intentional configuration/toolchain errors: abort the
// build with a clear message instead of shipping a wrong-architecture binary.
#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

#[path = "../../tools/native_helper_build.rs"]
mod native_helper_build;

use std::env;
use std::path::PathBuf;

fn build_native_updater() {
    let target_arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let script = std::path::absolute(manifest_dir.join("../../tools/updater/build.ps1"))
        .expect("Bad updater build script path");
    let source = std::path::absolute(manifest_dir.join("../../tools/updater/updater.c"))
        .expect("Bad updater source path");

    println!("cargo:rerun-if-changed={}", source.to_string_lossy());
    println!("cargo:rerun-if-changed={}", script.to_string_lossy());
    for var in native_helper_build::COMPILER_ENV_VARS {
        println!("cargo:rerun-if-env-changed={var}");
    }

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let output_dir = out_dir.join("updater");
    let updater = native_helper_build::ensure_native_helper(
        "updater",
        &target_arch,
        &script,
        &source,
        &output_dir,
        "OpenTaskbarUpdater.exe",
    )
    .unwrap_or_else(|err| panic!("{err}"));

    println!(
        "cargo:rustc-env=OT_UPDATER_EXE={}",
        updater.to_string_lossy()
    );
}

fn main() {
    println!("cargo:rerun-if-env-changed=OPENTASKBAR_RELEASE_TAG");
    let tag = env::var("OPENTASKBAR_RELEASE_TAG")
        .unwrap_or_else(|_| format!("v{}", env!("CARGO_PKG_VERSION")));
    let version = tag.strip_prefix('v').unwrap_or(&tag);
    println!("cargo:rustc-env=OT_RELEASE_VERSION={version}");
    println!("cargo:rustc-env=OT_DISPLAY_VERSION=v{version}");
    println!("cargo:rerun-if-changed=resources/opentaskbar.rc");
    println!("cargo:rerun-if-changed=resources/OpenTaskBar.ico");

    if env::var_os("CARGO_CFG_WINDOWS").is_some() {
        embed_resource::compile("resources/opentaskbar.rc", embed_resource::NONE)
            .manifest_optional()
            .unwrap();
        build_native_updater();
    }
}
