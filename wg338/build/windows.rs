//! Link the icon group into the executable built by Cargo, including debug builds.
use std::{env, path::Path, process::Command};

pub(super) fn link_icon(out: &Path) {
    const RESOURCE: &str = "assets/icon/wg338.res";
    println!("cargo:rerun-if-changed={RESOURCE}");
    let resource = Path::new(&env::var_os("CARGO_MANIFEST_DIR").expect("Cargo manifest directory"))
        .join(RESOURCE);
    let target = env::var("TARGET").expect("Cargo target triple");
    let resource = if target.ends_with("-windows-gnu") {
        // MSVC and LLVM link the .res directly. GNU ld needs a target-specific COFF object.
        println!("cargo:rerun-if-env-changed=WINDRES");
        let windres = env::var_os("WINDRES").unwrap_or_else(|| {
            if env::var("HOST").as_deref() == Ok(target.as_str()) {
                return "windres".into();
            }
            let arch = env::var("CARGO_CFG_TARGET_ARCH").expect("Cargo target architecture");
            let arch = if arch == "x86" { "i686" } else { &arch };
            format!("{arch}-w64-mingw32-windres").into()
        });
        let object = out.join("wg338-icon.o");
        let status = Command::new(windres)
            .args(["-J", "res", "-O", "coff", "-i"])
            .arg(&resource)
            .arg("-o")
            .arg(&object)
            .status()
            .expect("run the MinGW resource compiler (set WINDRES to its path)");
        assert!(
            status.success(),
            "could not convert the WG-338 icon to COFF"
        );
        object
    } else {
        resource
    };
    println!("cargo:rustc-link-arg-bin=wg338={}", resource.display());
}
