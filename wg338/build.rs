//! Compile the rack's four factory banks from the FM-1's editable MIDI clips.

#[path = "../wavegraph-fm1/assets/patterns.rs"]
mod patterns;
#[path = "build/splash.rs"]
mod splash;
#[path = "build/windows.rs"]
mod windows;

use std::{
    env,
    path::{Path, PathBuf},
};

fn main() {
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo output directory"));
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        windows::link_icon(&out);
    }
    println!("cargo:rerun-if-changed=../wavegraph-fm1/assets/wordmark.2bpp");
    println!("cargo:rerun-if-changed=build/splash.rs");
    splash::write(&out);
    println!("cargo:rerun-if-changed=../wavegraph-fm1/assets/patterns.rs");
    patterns::compile_banks(
        Path::new("../wavegraph-fm1/patterns"),
        patterns::BANKS,
        &out,
    );
}
