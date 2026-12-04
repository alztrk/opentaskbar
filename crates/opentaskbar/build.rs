// Build-time failures are intentional configuration/toolchain errors.
#![allow(clippy::unwrap_used)]

use std::env;

fn main() {
    // The icon/manifest resources live in the app crate and are embedded into
    // the product binary here: `embed_resource` emits `rustc-link-arg-bins`,
    // which only applies to the owning package's bins.
    println!("cargo:rerun-if-changed=../opentaskbar-app/resources/opentaskbar.rc");
    println!("cargo:rerun-if-changed=../opentaskbar-app/resources/OpenTaskBar.ico");
    println!("cargo:rerun-if-changed=../opentaskbar-app/resources/opentaskbar.manifest.xml");

    if env::var_os("CARGO_CFG_WINDOWS").is_some() {
        embed_resource::compile(
            "../opentaskbar-app/resources/opentaskbar.rc",
            embed_resource::NONE,
        )
        .manifest_optional()
        .unwrap();
    }
}
