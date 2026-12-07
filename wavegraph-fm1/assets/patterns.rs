//! Compile Standard MIDI Files on the host. The audio interrupt only reads ROM events.

use midly::{Format, MetaMessage, MidiMessage, Smf, Timing, TrackEventKind};
use std::{fs, path::Path};

const TICKS_PER_BEAT: u64 = 32;
const BAR: u64 = TICKS_PER_BEAT * 4;

/// Directory order in the WGS1 flash image.
pub(super) const BANKS: &[&str] = &[
    "mono",
    "organ",
    "tb303-low",
    "tr909",
    "tr808",
    "supersaw",
    "wavetable",
    "tb303-high",
    "sampler",
    "house-m7",
];

#[allow(
    clippy::arithmetic_side_effects,
    reason = "The directory has exactly one two-byte entry per factory clip."
)]
pub(super) fn compile_banks(root: &Path, banks: &[&str], out: &Path) {
    // Offsets are absolute within the payload. The last factory byte is followed
    // by the saved step records; each flash copy contains the entire bank.
    let mut payload = vec![0; 6 + 2 * 8 * banks.len()];
    payload[..4].copy_from_slice(b"WGS1");
    let mut directory = 6;
    for &bank in banks {
        for slot in 1..=8 {
            let filename = format!("{}/{bank}/{slot:02}.mid", root.display());
            println!("cargo:rerun-if-changed={filename}");
            let bytes = fs::read(&filename).expect(&filename);
            let clip = compile(&bytes, bank).unwrap_or_else(|why| {
                eprintln!("{filename}: {why}");
                std::process::exit(1)
            });
            let offset = u16::try_from(payload.len()).expect("bank offset");
            payload[directory..directory + 2].copy_from_slice(&offset.to_le_bytes());
            directory += 2;
            payload.extend(clip);
        }
    }
    let end = u16::try_from(payload.len()).expect("factory bank size");
    payload[4..6].copy_from_slice(&end.to_le_bytes());
    fs::write(out.join("patterns.bin"), payload).expect("write pattern banks");
}

#[allow(
    clippy::arithmetic_side_effects,
    reason = "Four bars constrain event times; the checked scale operates on u64."
)]
fn compile(bytes: &[u8], bank: &str) -> Result<Vec<u8>, String> {
    let smf = Smf::parse(bytes).map_err(|e| e.to_string())?;
    let Timing::Metrical(ppqn) = smf.header.timing else {
        return Err("use musical PPQN timing".into());
    };
    let ppqn = u64::from(ppqn.as_int());
    if ppqn == 0 || matches!(smf.header.format, Format::Sequential) {
        return Err("use SMF format 0 or 1 and a positive PPQN".into());
    }
    let mut events = Vec::new();
    let mut length = 0;
    let mut input_channel = None;
    for track in smf.tracks {
        let mut time = 0_u64;
        for event in track {
            time += u64::from(event.delta.as_int());
            if time > 16 * ppqn {
                return Err("pattern exceeds four bars of 4/4".into());
            }
            let tick = (time * TICKS_PER_BEAT + ppqn / 2) / ppqn;
            length = length.max(tick);
            let TrackEventKind::Midi { channel, message } = event.kind else {
                if matches!(event.kind, TrackEventKind::Meta(MetaMessage::TimeSignature(n, d, ..)) if (n,d) != (4,2))
                {
                    return Err("use a 4/4 clip".into());
                }
                continue;
            };
            if input_channel
                .replace(channel)
                .is_some_and(|old| old != channel)
            {
                return Err("export one instrument channel per clip".into());
            }
            let (kind, key, value): (u8, u8, u8) = match message {
                MidiMessage::NoteOn { key, vel } if vel.as_int() != 0 => {
                    (9, key.as_int(), vel.as_int())
                }
                MidiMessage::NoteOff { key, vel } | MidiMessage::NoteOn { key, vel } => {
                    (8, key.as_int(), vel.as_int())
                }
                MidiMessage::Controller { controller, value } => {
                    (11, controller.as_int(), value.as_int())
                }
                _ => return Err("use note and control-change messages".into()),
            };
            if matches!((kind, key), (11, 120..=127)) {
                return Err("channel-mode messages are reserved for the transport".into());
            }
            events.push((tick, kind, key, value));
        }
    }
    events.sort_by_key(|e| e.0); // stable, preserving file order for simultaneous events
    let bars = length.div_ceil(BAR).max(1);
    let mut pitches: Vec<_> = events.iter().filter(|e| e.1 == 9).map(|e| e.2).collect();
    pitches.sort_unstable_by(|a, b| b.cmp(a));
    pitches.dedup();
    let mut data = vec![
        u8::try_from(bars).map_err(|_| "too many bars")?,
        u8::try_from(pitches.len()).map_err(|_| "too many pitches")?,
    ];
    data.extend(
        u16::try_from(events.len())
            .map_err(|_| "too many events")?
            .to_le_bytes(),
    );
    data.extend(pitches);
    let kit = matches!(bank, "tr808" | "tr909");
    let mut held_since = [None; 128];
    let mut last_tick = None;
    let mut messages = 0;
    let mut hits = 0;
    for (tick, kind, key, value) in events {
        if tick == bars * BAR && kind != 8 {
            return Err("last onset or controller needs time before the loop ends".into());
        }
        if last_tick != Some(tick) {
            last_tick = Some(tick);
            messages = 0;
            hits = 0;
        }
        messages += 1;
        hits += usize::from(kind == 9);
        // At 300 BPM on the FM-1, at most one tick falls in a DMA half.
        // Kits can also receive all 40 buffered live strikes in that same half.
        if messages > 16 || (kit && hits > 6) {
            return Err(format!("too many simultaneous messages at tick {tick}"));
        }
        let held = &mut held_since[usize::from(key)];
        if kind == 9 {
            if held.replace(tick).is_some() {
                return Err(format!("overlapping strikes of pitch {key} at tick {tick}"));
            }
            if !kit && held_since.iter().flatten().count() > 4 {
                return Err(format!("more than four held notes at tick {tick}"));
            }
        } else if kind == 8 && held.take() == Some(tick) {
            return Err(format!(
                "note {key} is shorter than the 32 PPQN grid at tick {tick}"
            ));
        }
        // Bits 4..12 carry the musical tick, bits 0..3 the MIDI status nibble.
        data.extend(
            u16::try_from((tick << 4) | u64::from(kind))
                .map_err(|_| "tick exceeds the MIDI bank format")?
                .to_le_bytes(),
        );
        data.extend([key, value]);
    }
    if held_since.iter().any(Option::is_some) {
        return Err("end each held note before or at the loop boundary".into());
    }
    Ok(data)
}
