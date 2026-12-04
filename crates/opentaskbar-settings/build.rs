// Build-time failures are intentional configuration/toolchain errors.
#![allow(clippy::unwrap_used)]

use std::env;

fn main() {
    println!("cargo:rerun-if-changed=resources/opentaskbar_settings.rc");
    println!("cargo:rerun-if-changed=../opentaskbar-app/resources/OpenTaskBar.ico");

    if env::var_os("CARGO_CFG_WINDOWS").is_some() {
        embed_resource::compile("resources/opentaskbar_settings.rc", embed_resource::NONE)
            .manifest_optional()
            .unwrap();
    }
}
