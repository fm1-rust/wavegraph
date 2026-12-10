//! Prepare the desktop splash screen and application icon.

#[path = "build/windows.rs"]
mod windows;

use std::{env, path::PathBuf};

fn main() {
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo output directory"));
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        windows::link_icon(&out);
    }
    wavegraph_ui::splash::build::write(&out, "WG-338", env!("CARGO_PKG_VERSION"), "Loading rack…")
        .expect("write splash artwork");
}
