//! Compile the selected banks and, for FM-1 sync, identify the complete factory image.

#[path = "src/catalog.rs"]
mod catalog;
#[path = "src/format.rs"]
mod format;
#[path = "build/midi.rs"]
mod midi;

use catalog::{Bank, FM1_BANKS};
use core::array;
use format::SLOTS;
use std::{env, fs, path::PathBuf};

type Clips = [Vec<u8>; SLOTS];

fn read_bank(name: &str) -> Clips {
    array::from_fn(|index| {
        let slot = index.saturating_add(1);
        let file = format!("midi/{name}/{slot:02}.mid");
        println!("cargo:rerun-if-changed={file}");
        let bytes = fs::read(&file).expect(&file);
        midi::compile(&bytes, name).unwrap_or_else(|why| {
            eprintln!("{file}: {why}");
            std::process::exit(1)
        })
    })
}

#[allow(
    clippy::arithmetic_side_effects,
    reason = "Each clip has one two-byte directory entry."
)]
fn image(banks: &[&Clips], slots: usize) -> Vec<u8> {
    let mut payload = vec![0; 6 + 2 * slots * banks.len()];
    payload[..4].copy_from_slice(b"WGS1");
    let mut directory = 6;
    for clip in banks.iter().flat_map(|bank| &bank[..slots]) {
        let offset = u16::try_from(payload.len()).expect("bank offset");
        payload[directory..directory + 2].copy_from_slice(&offset.to_le_bytes());
        directory += 2;
        payload.extend(clip);
    }
    let end = u16::try_from(payload.len()).expect("factory bank size");
    payload[4..6].copy_from_slice(&end.to_le_bytes());
    payload
}

fn main() {
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo output directory"));
    let mut banks = Vec::new();
    for &name in FM1_BANKS {
        let enabled = Bank::ALL.iter().any(|&(_, source)| source == name);
        if enabled || cfg!(feature = "fm1-sync") {
            banks.push((enabled, read_bank(name)));
        }
    }
    #[cfg(not(feature = "fm1"))]
    {
        let selected: Vec<_> = banks
            .iter()
            .filter(|(enabled, _)| *enabled)
            .map(|(_, clips)| clips)
            .collect();
        fs::write(out.join("patterns.bin"), image(&selected, SLOTS)).expect("write selected banks");
    }
    #[cfg(feature = "fm1-sync")]
    {
        let full: Vec<_> = banks.iter().map(|(_, clips)| clips).collect();
        fs::write(out.join("fm1.bin"), image(&full, SLOTS)).expect("write FM-1 factory image");
        fs::write(out.join("eight-slot.bin"), image(&full, 8)).expect("write legacy sync seed");
    }
}
