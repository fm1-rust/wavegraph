//! Compile the rack's four factory banks from the FM-1's editable MIDI clips.

#[path = "build/patterns.rs"]
mod patterns;
#[path = "build/splash.rs"]
mod splash;
#[path = "build/windows.rs"]
mod windows;

use std::{
    env, fs, io,
    path::{Path, PathBuf},
};

fn main() -> io::Result<()> {
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo output directory"));
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        windows::link_icon(&out);
    }
    let firmware = Path::new("../wavegraph-fm1");
    let bundled = Path::new("assets");
    let (wordmark, notice) = if firmware.join("Cargo.toml").is_file() {
        // In a checkout, edits to the FM-1 MIDI clips play immediately.
        patterns::compile_banks(&firmware.join("patterns"), patterns::BANKS, &out);
        (
            firmware.join("assets/wordmark.2bpp"),
            firmware.join("patterns/NOTICE.txt"),
        )
    } else {
        copy(&bundled.join("patterns.bin"), &out.join("patterns.bin"))?;
        (
            bundled.join("wordmark.2bpp"),
            bundled.join("Pattern-NOTICE.txt"),
        )
    };
    copy(&wordmark, &out.join("wordmark.2bpp"))?;
    copy(&notice, &out.join("Pattern-NOTICE.txt"))?;
    println!("cargo:rerun-if-changed=build/splash.rs");
    println!("cargo:rerun-if-changed=build/patterns.rs");
    splash::write(&out, &fs::read(&wordmark)?);
    Ok(())
}

fn copy(source: &Path, destination: &Path) -> io::Result<()> {
    println!("cargo:rerun-if-changed={}", source.display());
    fs::copy(source, destination)?;
    Ok(())
}
