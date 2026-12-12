//! Derive static MIDI dispatch for a kit from its WGL note outlets.

use super::{at_path, read_source, write_output};
use crate::{NoteOutlet, compile_note_patch};
use alloc::{format, vec::Vec};
use std::{
    io::{self, Write},
    path::Path,
};

/// Bind the outlets of a WGL note patch to the calling crate's `Voice` enum.
///
/// Pass a path relative to the package root. Cargo watches that file for
/// edits. Include `OUT_DIR/midi.rs` in the module that defines `Voice`.
/// The generated `const` methods accept every receive alias and transmit the
/// first key of each outlet. Rust checks that every variant has a binding
/// and that each receive key selects exactly one voice.
///
/// ```no_run
/// fn main() -> std::io::Result<()> {
///     wavegraph_compiler::build::note_bindings("tr808.wg")
/// }
/// ```
///
/// # Errors
/// Returns an error if the patch cannot be read or compiled, an outlet has
/// no trigger keys, or the generated file cannot be written to Cargo's output
/// directory.
pub fn note_bindings(patch: impl AsRef<Path>) -> io::Result<()> {
    let path = patch.as_ref();
    let source = read_source(path)?;
    let bindings = voice_wiring(&source).map_err(|e| at_path(path, e))?;
    write_output(Path::new("midi.rs"), &bindings)
}

fn voice_wiring(source: &str) -> io::Result<Vec<u8>> {
    let outlets =
        compile_note_patch(source).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    let mut bindings = include_bytes!("midi_wiring.rs").to_vec();
    writeln!(bindings, "\nmidi_wiring! {{")?;
    for NoteOutlet { name, keys } in outlets {
        if keys.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("outlet '{name}' has no trigger keys"),
            ));
        }
        writeln!(bindings, "    {name} => {keys:?},")?;
    }
    writeln!(bindings, "}}")?;
    Ok(bindings)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::string::ToString;

    #[test]
    fn a_voice_binding_requires_a_transmit_key() {
        let source = "
            patch Hats
                inlet n
                outlet closed n.out keys=42
            end
            inlet midi
            node hats Hats
            connect midi.out hats.n
            outlet Hat hats.closed keys=46";
        let outlets = compile_note_patch(source).expect("valid filtered cable");
        assert!(outlets[0].keys.is_empty());
        let error = voice_wiring(source).expect_err("a voice needs a primary key");
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert!(error.to_string().contains("outlet 'Hat'"));
    }
}
