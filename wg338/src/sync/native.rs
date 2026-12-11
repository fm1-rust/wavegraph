//! WGS1 song and step overlays. Keep original records for untouched bars,
//! including FM-1-only ties, alternate instruments and compact generator data.
#![allow(
    clippy::arithmetic_side_effects,
    reason = "Validated WGS1 fields bound each slot to four bars, sixteen steps and six MIDI voices."
)]
use alloc::collections::BTreeMap;
use std::io;
use wavegraph::{Arrangement, BankStep, Editor, Note, Scene, SceneLane, Step};
use wavegraph_808::Voice as Drum808;
use wavegraph_909::Voice as Drum909;
use wavegraph_patterns::fm1::{self, Scene as NativeScene, Song};
use wavegraph_sequencer::song::Take;

const RACK: [u16; 4] = [0x0200, 0x1200, 0x2400, 0x3300];
// Dry-stem order to WGS1 lane bit. The 808 cowbell shares the 909 ride's slot.
const LANES_808: [usize; 6] = [0, 1, 3, 4, 2, 5];
pub(super) const MAX_TAIL: usize = fm1::EDIT_CAPACITY;
pub(super) fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "Invalid FM-1 sequence bank")
}

pub(crate) fn host_scene(nodes: [u8; 4], scene: NativeScene) -> io::Result<Scene> {
    Scene::new(
        nodes
            .into_iter()
            .zip(scene.slots())
            .zip(scene.enabled())
            .map(|((node, slot), enabled)| SceneLane {
                node,
                slot,
                enabled,
            }),
    )
}

fn native_scene(scene: &Scene, nodes: [u8; 4]) -> io::Result<NativeScene> {
    if scene.lanes().len() != nodes.len() {
        return Err(invalid());
    }
    let mut slots = [0; 4];
    let mut enabled = [false; 4];
    for (i, node) in nodes.into_iter().enumerate() {
        let lane = scene
            .lanes()
            .iter()
            .find(|lane| lane.node == node)
            .ok_or_else(invalid)?;
        slots[i] = lane.slot;
        enabled[i] = lane.enabled;
    }
    NativeScene::new(slots, enabled).ok_or_else(invalid)
}

fn translate_song<A: wavegraph_sequencer::song::Scene, B: wavegraph_sequencer::song::Scene>(
    from: &wavegraph_sequencer::song::Song<A>,
    mut convert: impl FnMut(A) -> io::Result<B>,
) -> io::Result<wavegraph_sequencer::song::Song<B>> {
    let mut to = wavegraph_sequencer::song::Song::<B>::INITIAL;
    for (out, scene) in to.scenes.iter_mut().zip(from.scenes) {
        *out = convert(scene)?;
    }
    let initial = convert(from.take.initial)?;
    let mut launches = [0; 16];
    let len = from
        .take
        .encode_launches(&mut launches)
        .ok_or_else(invalid)?;
    to.take = Take::from_launches(initial, from.take.bars, &launches[..len]).ok_or_else(invalid)?;
    Ok(to)
}

#[derive(Clone, Copy, Default)]
struct NativeStep {
    mask: u8,
    notes: [u16; 6],
}

fn word(input: &mut &[u8]) -> Option<u16> {
    Some(u16::from_le_bytes(*input.split_off(..2)?.first_chunk()?))
}
fn byte(input: &mut &[u8]) -> Option<u8> {
    input.split_off_first().copied()
}
fn kit(id: u16) -> bool {
    matches!((id >> 8) & 15, 3 | 4)
}
fn pads(id: u16) -> [u8; 6] {
    let mut keys = Drum909::ALL.map(Drum909::midi_note);
    if (id >> 8) & 15 == 4 {
        for (lane, voice) in LANES_808.into_iter().zip(Drum808::ALL) {
            keys[lane] = voice.midi_note();
        }
    }
    keys
}
fn voice(track: usize, note: u8) -> Option<usize> {
    if track == 2 {
        return Drum808::from_midi_note(note).map(|voice| LANES_808[voice as usize]);
    }
    Drum909::from_midi_note(note).map(|voice| voice as usize)
}
fn row(input: &mut &[u8], tag: u16) -> Option<[NativeStep; 16]> {
    let mut steps = [NativeStep::default(); 16];
    let drums = kit(tag);
    if tag & 0x8000 != 0 {
        for step in &mut steps {
            let note = word(input)?;
            let [hits, vel] = note.to_le_bytes();
            if drums {
                step.mask = 0x80 | 0x3f;
                for (i, pitch) in pads(tag).into_iter().enumerate() {
                    if step.mask & hits & (1 << i) != 0 {
                        step.notes[i] = u16::from_le_bytes([pitch, vel]);
                    }
                }
            } else {
                step.mask = 0xc0 | u8::from(vel != 0);
                step.notes[0] = note;
            }
        }
    } else {
        let mask = word(input)?;
        if mask == 0 {
            return None;
        }
        for (i, step) in steps.iter_mut().enumerate() {
            if mask & (1 << i) == 0 {
                continue;
            }
            step.mask = byte(input)?;
            if step.mask & 0x80 == 0 {
                return None;
            }
            let voices = step.mask & 63;
            let stored = if drums { byte(input)? } else { voices };
            if stored & !voices != 0 {
                return None;
            }
            for (v, note) in step.notes.iter_mut().enumerate() {
                if stored & (1 << v) != 0 {
                    *note = word(input)?;
                }
            }
        }
    }
    Some(steps)
}

impl NativeStep {
    fn packed(self, id: u16) -> Option<u16> {
        if !kit(id) {
            return (self.mask & 0x40 != 0).then_some(self.notes[0]);
        }
        let voices = 0x3f;
        if self.mask != 0x80 | voices {
            return None;
        }
        let mut hits = 0;
        let mut velocity = 0;
        let keys = pads(id);
        for (i, word) in self.notes.into_iter().enumerate() {
            if word == 0 {
                continue;
            }
            let [pitch, strength] = word.to_le_bytes();
            if voices & (1 << i) == 0
                || strength == 0
                || pitch != keys[i]
                || (velocity != 0 && velocity != strength)
            {
                return None;
            }
            hits |= 1 << i;
            velocity = strength;
        }
        Some(u16::from_le_bytes([hits, velocity]))
    }
}

fn encode_row(id: u16, steps: &[NativeStep; 16]) -> Option<Vec<u8>> {
    let mut words = [0; 16];
    if words.iter_mut().zip(steps).all(|(out, step)| {
        step.packed(id).is_some_and(|word| {
            *out = word;
            true
        })
    }) {
        let mut bytes = (id | 0x8000).to_le_bytes().to_vec();
        bytes.extend(words.into_iter().flat_map(u16::to_le_bytes));
        return Some(bytes);
    }
    let mut mask = 0u16;
    let mut bytes = id.to_le_bytes().to_vec();
    bytes.extend([0; 2]);
    for (i, step) in steps.iter().enumerate() {
        if step.mask == 0 {
            continue;
        }
        mask |= 1 << i;
        bytes.push(step.mask);
        let mut stored = step.mask & 63;
        if kit(id) {
            for (v, n) in step.notes.iter().enumerate() {
                if *n == 0 {
                    stored &= !(1 << v);
                }
            }
            bytes.push(stored);
        }
        for (v, n) in step.notes.iter().enumerate() {
            if stored & (1 << v) != 0 {
                bytes.extend(n.to_le_bytes());
            }
        }
    }
    bytes[2..4].copy_from_slice(&mask.to_le_bytes());
    (mask != 0).then_some(bytes)
}

#[derive(Clone)]
pub(crate) struct Bank {
    pub(crate) song: Song,
    bars: BTreeMap<u16, Vec<u8>>,
}
impl Default for Bank {
    fn default() -> Self {
        Self {
            song: Song::INITIAL,
            bars: BTreeMap::new(),
        }
    }
}
impl Bank {
    pub(crate) fn arrangement(&self, nodes: [u8; 4]) -> io::Result<Arrangement> {
        translate_song(&self.song, |scene| host_scene(nodes, scene))
    }

    pub(super) fn decode(mut input: &[u8]) -> Option<Self> {
        if input.len() > MAX_TAIL {
            return None;
        }
        let (song, steps) = fm1::read_song(input)?;
        let mut bank = Self {
            song,
            bars: BTreeMap::new(),
        };
        input = steps;
        let mut prev = 0;
        while !input.is_empty() {
            let start = input;
            let tag = word(&mut input)?;
            let id = tag & 0x7fff;
            if id <= prev
                || id >> 12 >= 4
                || (id >> 8) & 15 >= 12
                || fm1::slot_bar(id.to_le_bytes()[0]).is_none()
            {
                return None;
            }
            row(&mut input, tag)?;
            bank.bars
                .insert(id, start[..start.len() - input.len()].to_vec());
            prev = id;
        }
        Some(bank)
    }

    pub(super) fn encode(&self) -> io::Result<Vec<u8>> {
        let mut song = [0; fm1::MAX_SONG_LEN];
        let len = fm1::write_song(&self.song, &mut song).ok_or_else(invalid)?;
        let mut bytes = song[..len].to_vec();
        for record in self.bars.values() {
            bytes.extend(record);
        }
        if bytes.len() > MAX_TAIL {
            return Err(io::Error::other(
                "Bank full. The FM-1 has no room for these edits.",
            ));
        }
        Ok(bytes)
    }

    /// Keep the destination's unrelated strip/instrument pairs. A fresh desktop
    /// session has no recorded take to send, so keep the device's existing take.
    pub(super) fn merge(&mut self, local: &Self, received_take: bool) {
        self.bars.retain(|id, _| !RACK.contains(&(id & 0xff00)));
        self.bars.extend(
            local
                .bars
                .iter()
                .filter(|(id, _)| RACK.contains(&(**id & 0xff00)))
                .map(|(id, b)| (*id, b.clone())),
        );
        self.song.scenes = local.song.scenes;
        if received_take {
            self.song.take = local.song.take;
        }
    }

    fn steps(&self, id: u16) -> io::Result<[NativeStep; 16]> {
        let Some(data) = self.bars.get(&id) else {
            return Ok([NativeStep::default(); 16]);
        };
        let mut input = data.as_slice();
        let tag = word(&mut input).ok_or_else(invalid)?;
        row(&mut input, tag).ok_or_else(invalid)
    }

    fn slots(&self) -> io::Result<Vec<Vec<Grid>>> {
        let mut banks = Vec::new();
        for (track, bank) in crate::patterns::banks().into_iter().enumerate() {
            let mut slots = Vec::new();
            for (slot, clip) in bank.clips.into_iter().enumerate() {
                let mut grid = Grid {
                    notes: clip.steps,
                    slide: clip.slide,
                };
                for bar in 0..grid.notes.len() / 16 {
                    for (step, edit) in self
                        .steps(bar_id(track, slot, bar))?
                        .into_iter()
                        .enumerate()
                    {
                        if edit.mask == 0 {
                            continue;
                        }
                        let index = bar * 16 + step;
                        let notes = &mut grid.notes[index];
                        if track < 2 {
                            notes.clear();
                        } else {
                            notes.retain(|n| {
                                voice(track, n.number).is_none_or(|v| edit.mask & (1 << v) == 0)
                            });
                        }
                        for (v, n) in edit.notes.into_iter().enumerate() {
                            let [p, vel] = n.to_le_bytes();
                            if edit.mask & (1 << v) != 0 && vel & 127 != 0 {
                                notes
                                    .push(Note {
                                        number: p & 127,
                                        velocity: vel & 127,
                                    })
                                    .map_err(|_| invalid())?;
                            }
                        }
                        if track < 2 && edit.mask & 0x40 != 0 {
                            let prev = (index + grid.slide.len() - 1) % grid.slide.len();
                            grid.slide[prev] = edit.notes[0] & 0x8000 != 0;
                        }
                    }
                }
                slots.push(grid);
            }
            banks.push(slots);
        }
        Ok(banks)
    }

    pub(crate) fn apply(&self, editor: &mut Editor, nodes: [u8; 4]) -> io::Result<()> {
        let mut changes = Vec::new();
        for (node, slots) in nodes.into_iter().zip(self.slots()?) {
            for (s, grid) in slots.into_iter().enumerate() {
                let slot = u8::try_from(s).map_err(|_| invalid())?;
                let live = editor.slot_pattern(node, slot).ok_or_else(invalid)?;
                if live.steps.len() < grid.notes.len() {
                    return Err(invalid());
                }
                for (index, (notes, slide)) in grid.notes.into_iter().zip(grid.slide).enumerate() {
                    if live.steps[index] != notes || live.slide[index] != slide {
                        changes.push(BankStep {
                            node,
                            slot,
                            index,
                            notes,
                            slide,
                        });
                    }
                }
            }
        }
        editor.apply_bank_steps_and_arrangement(changes, self.arrangement(nodes)?)
    }

    pub(crate) fn capture(&self, editor: &Editor, nodes: [u8; 4]) -> io::Result<Self> {
        let mut bank = self.clone();
        if let Some(song) = editor.arrangement() {
            bank.song = translate_song(&song, |scene| native_scene(&scene, nodes))?;
        }
        for (track, (slots, node)) in self.slots()?.into_iter().zip(nodes).enumerate() {
            for (slot, grid) in slots.into_iter().enumerate() {
                let live = editor
                    .slot_pattern(node, u8::try_from(slot).map_err(|_| invalid())?)
                    .ok_or_else(invalid)?;
                let count = grid.notes.len();
                if live.steps.len() < count {
                    return Err(invalid());
                }
                for bar in 0..count / 16 {
                    let id = bar_id(track, slot, bar);
                    let mut steps = self.steps(id)?;
                    let mut changed = false;
                    for (i, step) in steps.iter_mut().enumerate() {
                        let index = bar * 16 + i;
                        let prev = (index + count - 1) % count;
                        let notes = &live.steps[index];
                        let old = &grid.notes[index];
                        if track >= 2 {
                            for v in 0..step.notes.len() {
                                let hit = |notes: &Step| {
                                    notes
                                        .iter()
                                        .copied()
                                        .find(|n| voice(track, n.number) == Some(v))
                                };
                                if hit(notes) != hit(old) {
                                    changed = true;
                                    step.mask |= 0x80 | (1 << v);
                                    step.notes[v] = hit(notes)
                                        .map_or(0, |n| u16::from_le_bytes([n.number, n.velocity]));
                                }
                            }
                        } else {
                            let incoming = live.slide[prev] != grid.slide[prev];
                            let outgoing = live.slide[index] != grid.slide[index];
                            if old == notes && !incoming && !outgoing {
                                continue;
                            }
                            changed = true;
                            let [mut pitch, mut velocity] = step.notes[0].to_le_bytes();
                            pitch &= 128;
                            velocity &= 128;
                            if incoming || outgoing {
                                // Native ties live on the source, native slides on the destination.
                                // Entering generator mode also makes the incoming flag explicit.
                                velocity = u8::from(live.slide[prev]) << 7;
                                if outgoing {
                                    pitch = u8::from(live.slide[index]) << 7;
                                }
                            }
                            if let Some(n) = notes.first() {
                                pitch |= n.number;
                                velocity |= n.velocity;
                            }
                            let generated = step.mask & 0x40 != 0 || incoming || outgoing;
                            step.mask = 0x80
                                | (u8::from(generated) << 6)
                                | u8::from(!notes.is_empty() || pitch != 0 || velocity != 0);
                            step.notes[0] = u16::from_le_bytes([pitch, velocity]);
                        }
                    }
                    if changed && let Some(bytes) = encode_row(id, &steps) {
                        bank.bars.insert(id, bytes);
                    }
                }
            }
        }
        Ok(bank)
    }
}
struct Grid {
    notes: Vec<Step>,
    slide: Vec<bool>,
}
fn bar_id(track: usize, slot: usize, bar: usize) -> u16 {
    let slot = u8::try_from(slot).expect("factory slot index");
    let bar = u8::try_from(bar).expect("factory bar index");
    RACK[track] | u16::from(fm1::bar_key(slot, bar).expect("valid factory slot and bar"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use wavegraph::{Host, OutputMode, RACK_3389};

    #[test]
    fn shared_arrangement_round_trip_preserves_the_compact_take() -> io::Result<()> {
        let mut original = Song::INITIAL;
        original.scenes[1] =
            NativeScene::new([15, 14, 8, 2], [true, false, false, true]).expect("valid scene");
        original.take =
            Take::from_launches(original.scenes[1], 32, &[0x1f; 16]).expect("valid take");
        let nodes = [18, 3, 72, 0];
        let shared = translate_song(&original, |s| host_scene(nodes, s))?;
        assert_eq!(shared.take.bars, 32);
        assert_eq!(
            (shared.take.launch(0), shared.take.launch(1)),
            (None, Some(1))
        );
        let restored = translate_song(&shared, |s| native_scene(&s, nodes))?;
        assert_eq!(restored, original);
        Ok(())
    }

    #[test]
    fn packed_808_bars_keep_old_hat_bits_and_round_trip_clap_and_cowbell() {
        let id = bar_id(2, 0, 0);
        let mut bytes = [0; 32];
        bytes[..4].copy_from_slice(&[0x18, 79, 0x24, 103]);
        let steps = row(&mut bytes.as_slice(), id | 0x8000).expect("packed bar");
        for (index, hits) in [(0, [(3, 42), (4, 46)]), (1, [(2, 39), (5, 56)])] {
            for (lane, key) in hits {
                assert_eq!(steps[index].notes[lane].to_le_bytes()[0], key);
                assert_eq!(voice(2, key), Some(lane));
            }
            assert_eq!(
                steps[index].packed(id).expect("compact step").to_le_bytes(),
                bytes[index * 2..][..2]
            );
        }
        assert_eq!(voice(2, Drum909::Ride.midi_note()), None);
        assert_eq!(voice(3, Drum808::Cowbell.midi_note()), None);
    }

    #[test]
    fn edit_receive_send_keeps_take_ties_other_parts_and_untouched_drum_voices() -> io::Result<()> {
        // Move the lead 303 to the last object-table entry and rename its WGL
        // alias. The saved FM-1 lane and its edited pattern still belong to track 1.
        let lead = RACK_3389
            .lines()
            .find(|l| l.starts_with("node acid "))
            .expect("rack lead");
        let source = format!("{}\n{lead}", RACK_3389.replace(lead, "")).replace("acid", "lead");
        let (host, mut editor) = Host::start_with_track_banks(
            &source,
            122,
            OutputMode::Headless,
            crate::patterns::banks(),
        )?;
        let nodes = crate::patterns::TRACKS
            .map(|id| editor.track_binding(id).expect("bound rack track").voice);
        assert!(nodes[0] > nodes[1]);
        let bindings = editor.track_bindings();
        assert!(bindings.iter().map(|b| b.id).eq(crate::patterns::TRACKS));
        for (binding, id) in bindings
            .iter()
            .zip(["tb303_1", "tb303_2", "tr808_1", "tr909_1"])
        {
            let instance = wavegraph::InstrumentId::parse(id).expect("canonical ID");
            assert_eq!(editor.instrument_binding(instance), Some(*binding));
            assert_eq!(binding.instrument.to_string(), id);
        }
        assert_eq!(editor.node_alias(nodes[0]), Some("lead"));
        let mut original = Bank::default();
        original.song.scenes[2] =
            NativeScene::new([15, 8, 13, 0], [true, false, true, false]).expect("valid scene");
        original.song.take =
            Take::from_launches(original.song.scenes[2], 32, &[0x1f; 16]).expect("valid take");
        let other = 0x0810u16;
        original
            .bars
            .insert(other, vec![0x10, 8, 1, 0, 0x81, 60, 110]);
        // A packed bass line carries a generated tie and incoming slide.
        let id = bar_id(0, 15, 0);
        let mut row = (id | 0x8000).to_le_bytes().to_vec();
        for i in 0..16 {
            row.extend([
                if i == 0 { 0x80 | 45 } else { 47 },
                if i == 1 { 0x80 | 110 } else { 96 },
            ]);
        }
        original.bars.insert(id, row);
        // Replace only the 909 closed hat in one step of the original multibar kit.
        let drums = bar_id(3, 0, 0);
        let mut partial = drums.to_le_bytes().to_vec();
        partial.extend([1, 0, 0x88, 8, 42, 85]);
        original.bars.insert(drums, partial);
        let bytes = original.encode()?;
        let received = Bank::decode(&bytes).ok_or_else(invalid)?;
        received.apply(&mut editor, nodes)?;
        let bass = editor.slot_pattern(nodes[0], 15).ok_or_else(invalid)?;
        assert_eq!(bass.steps[0][0].number, 45);
        assert!(bass.slide[0]);
        assert_eq!(received.capture(&editor, nodes)?.encode()?, bytes);
        editor.set_slot_step(
            nodes[1],
            5,
            3,
            &[Note {
                number: 61,
                velocity: 117,
            }],
        )?;
        editor.set_slot_slide(nodes[1], 5, 3, true)?;
        let local = received.capture(&editor, nodes)?;
        let mut destination = Bank::default();
        destination
            .bars
            .insert(other, vec![0x10, 8, 1, 0, 0x81, 65, 108]);
        let saved_other = destination.bars[&other].clone();
        destination.merge(&local, true);
        assert_eq!(destination.song, original.song);
        assert_eq!(destination.bars[&id], original.bars[&id]);
        assert_eq!(destination.bars[&drums], original.bars[&drums]);
        assert_eq!(destination.bars[&other], saved_other);
        let grid = destination.slots()?;
        assert_eq!(
            grid[1][5].notes[3][0],
            Note {
                number: 61,
                velocity: 117
            }
        );
        assert!(grid[1][5].slide[3]);
        // A changed strike can address an alternate sound on external hardware.
        let alt = Note {
            number: 44,
            velocity: 91,
        };
        editor.set_slot_step(nodes[3], 0, 0, &[alt])?;
        let edited = received.capture(&editor, nodes)?.encode()?;
        let round_trip = Bank::decode(&edited).ok_or_else(invalid)?.slots()?;
        assert_eq!(round_trip[3][0].notes[0].as_slice(), &[alt]);
        host.shutdown()
    }
    #[test]
    fn native_sync_preserves_the_desktop_loop_end_and_extra_bars() -> io::Result<()> {
        let (host, mut editor) = Host::start_with_track_banks(
            RACK_3389,
            122,
            OutputMode::Headless,
            crate::patterns::banks(),
        )?;
        let nodes =
            crate::patterns::TRACKS.map(|id| editor.track_binding(id).expect("rack voice").voice);
        let bank = Bank::default();
        let slot = (0..16)
            .find(|&s| editor.slot_loop_steps(nodes[0], s) == Some(16))
            .expect("single factory bar");
        let note = Note {
            number: 45,
            velocity: 113,
        };
        editor.set_slot_loop_steps(nodes[0], slot, 48)?;
        editor.set_slot_step(nodes[0], slot, 46, &[note])?;
        editor.set_slot_loop_steps(nodes[0], slot, 7)?;
        assert_eq!(bank.capture(&editor, nodes)?.encode()?, bank.encode()?);
        bank.apply(&mut editor, nodes)?;
        assert_eq!(editor.slot_loop_steps(nodes[0], slot), Some(7));
        assert_eq!(
            editor.slot_pattern(nodes[0], slot).expect("slot").steps[46].as_slice(),
            &[note]
        );
        host.shutdown()
    }

    #[test]
    fn malformed_song_or_truncated_steps_are_rejected() {
        assert!(Bank::decode(b"\0\0S1\x10\x00").is_none());
        assert!(Bank::decode(&[0x10, 2, 1, 0, 0x81, 60]).is_none());
        assert!(fm1::read_song(b"\0\0S1\x0c\0\0\0\0\0\0\0\0\0\0\0\x01\x21").is_none());
    }
}
