//! Bind the note patch's named outlets to Rust voices at build time.

use core::fmt::Write;
use std::{env, fs, path::PathBuf};
use wavegraph_compiler::compile_note_patch;

fn main() {
    println!("cargo:rerun-if-changed=tr909.wg");
    let outlets = compile_note_patch(include_str!("tr909.wg")).expect("valid tr909.wg");
    let mut bindings = String::from("midi_wiring! {\n");
    for outlet in outlets {
        assert!(
            !outlet.keys.is_empty(),
            "{} has no trigger keys",
            outlet.name
        );
        writeln!(bindings, "    {} => {:?},", outlet.name, outlet.keys).expect("write to string");
    }
    bindings.push_str("}\n");
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo build directory"));
    fs::write(out_dir.join("midi.rs"), bindings).expect("write 909 MIDI bindings");
}
