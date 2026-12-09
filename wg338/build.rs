//! Prepare the desktop splash screen and application icon.

#[path = "build/splash.rs"]
mod splash;
#[path = "build/windows.rs"]
mod windows;

use std::{env, path::PathBuf};

fn main() {
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo output directory"));
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        windows::link_icon(&out);
    }
    println!("cargo:rerun-if-changed=assets/splash");
    println!("cargo:rerun-if-changed=build/splash.rs");
    splash::write(&out);
}
