//! Read the same build-validated factory clips as the FM-1. Timed events
//! preserve the performance; the step grid is an editable view of its onsets.

use wavegraph::{ClipEvent, MidiMessage, PatternBank, PatternClip, Step};

pub(crate) const NAMES: [&str; 8] = [
    "Original",
    "Undertow",
    "Jack Track",
    "Negative Space",
    "Acid Trip – Pulse",
    "Acid Trip – Full Kit",
    "Acid Trip – Break",
    "Devil Fish",
];
pub(crate) const NOTICE: &str = include_str!(concat!(env!("OUT_DIR"), "/Pattern-NOTICE.txt"));

pub(super) const DATA: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/patterns.bin"));

pub(crate) fn banks() -> Vec<PatternBank> {
    // WGS1: magic, end of payload, then little-endian offsets for each clip.
    let offsets = DATA[6..].as_chunks::<2>().0;
    [
        ("acid", 2),
        ("harmony", 7),
        ("drums808", 4),
        ("drums909", 3),
    ]
    .into_iter()
    .map(|(alias, bank)| {
        let clips = offsets
            .as_chunks::<{ NAMES.len() }>()
            .0
            .get(bank)
            .expect("factory bank")
            .iter()
            .map(|entry| {
                let start = u16::from_le_bytes(*entry);
                unpack(&DATA[usize::from(start)..])
            })
            .collect();
        PatternBank {
            alias: alias.to_owned(),
            clips,
        }
    })
    .collect()
}

#[allow(
    clippy::arithmetic_side_effects,
    reason = "A build-validated clip has up to 128 distinct pitches and four bars of 128 ticks."
)]
fn unpack(data: &[u8]) -> PatternClip {
    let count = usize::from(u16::from_le_bytes([data[2], data[3]]));
    let step_count = usize::from(data[0]) * 16;
    let mut clip = PatternClip {
        steps: vec![Step::new(); step_count],
        slide: vec![false; step_count],
        events: Vec::with_capacity(count),
    };
    // Header, descending unique pitches, then four-byte timed MIDI messages.
    let records = &data[4 + usize::from(data[1])..];
    let mut slide_in = false;
    for event in &records.as_chunks::<4>().0[..count] {
        let tick = u16::from_le_bytes([event[0], event[1]]) >> 4;
        let status = (event[0] & 0x0f) << 4;
        let message = MidiMessage::decode([status, event[2], event[3]])
            .expect("FM-1 compiler validates note and controller messages");
        match message {
            MidiMessage::On(note) => {
                let step = usize::from(tick / 8);
                clip.steps[step]
                    .push(note)
                    .expect("at most six hits per step");
                if slide_in {
                    // The MIDI slide controller is sampled at the destination.
                    // The rack editor shows the slide on the source step.
                    clip.slide[step.checked_sub(1).unwrap_or(step_count - 1)] = true;
                }
            }
            MidiMessage::Control(102, value) => slide_in = value >= 64,
            MidiMessage::Off(_) | MidiMessage::Control(..) => {}
        }
        clip.events.push(ClipEvent { tick, message });
    }
    clip
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packaged_factory_assets() {
        use std::{fs, path::Path};

        let built = Path::new(env!("OUT_DIR"));
        let bundled = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
        let update = std::env::var("WG338_UPDATE_FACTORY_ASSETS").as_deref() == Ok("1");
        for name in ["patterns.bin", "Pattern-NOTICE.txt"] {
            let actual = fs::read(built.join(name)).expect("built factory asset");
            let path = bundled.join(name);
            if update {
                fs::write(&path, &actual).expect("update packaged factory asset");
            }
            assert!(
                actual == fs::read(&path).expect("packaged factory asset"),
                "{name} differs. Run WG338_UPDATE_FACTORY_ASSETS=1 cargo test -p wg338 packaged_factory_assets"
            );
        }
    }

    #[test]
    fn factory_rack_keeps_all_four_phrases_and_their_bar_counts() {
        let banks = banks();
        for bank in &banks {
            let steps: Vec<_> = bank.clips.iter().map(|clip| clip.steps.len()).collect();
            assert_eq!(steps, [64, 32, 16, 32, 16, 16, 32, 16]);
        }
        let low = &banks[0].clips[0];
        let high = &banks[1].clips[0];
        assert_eq!(low.steps[0][0].number, 38);
        assert_eq!(low.steps[0][0].velocity, 116);
        assert!(high.steps[0].is_empty());
        assert_eq!(high.steps[2][0].number, 57);
        // At tick 56 the bass slides A to C. Its A-off is delayed one tick
        // past the C-on. The editor marks the outgoing A and keeps C plain.
        assert!(low.slide[6]);
        assert!(!low.slide[7]);
        assert_eq!((low.steps[6][0].number, low.steps[7][0].number), (45, 48));
        assert!(
            low.events
                .iter()
                .any(|event| { event.tick == 57 && event.message == MidiMessage::Off(45) })
        );
        assert!(
            high.events
                .iter()
                .any(|event| matches!(event.message, MidiMessage::Control(20, 127)))
        );
        let bell = wavegraph_808::Voice::Cowbell.midi_note();
        assert!(banks[2].clips[0].events.iter().any(|event| {
            event.tick == 63 * 8 && matches!(event.message, MidiMessage::On(n) if n.number == bell)
        }));
        let hats = &banks[3].clips[4].steps[0];
        assert_eq!((hats[0].number, hats[1].number), (36, 42));
        assert!(banks[2].clips[4].steps[0].is_empty());
    }
}
