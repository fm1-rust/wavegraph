//! WGS1 song and step overlays. Keep original records for untouched bars,
//! including FM-1-only ties, alternate instruments and compact generator data.
#![allow(
    clippy::arithmetic_side_effects,
    reason = "Validated WGS1 fields bound each slot to four bars, sixteen steps and six MIDI voices."
)]
use alloc::collections::BTreeMap;
use std::io;
use wavegraph::{Arrangement, Editor, Scene, SceneLane, Step};
use wavegraph_808::Voice as Drum808;
use wavegraph_909::Voice as Drum909;
use wavegraph_patterns::bank::{self, Kit, Scene as NativeScene, Song, Step as NativeStep};
use wavegraph_sequencer::drum::DrumStep;
use wavegraph_sequencer::song::Take;

const RACK: [u16; 4] = [0x0200, 0x1200, 0x2400, 0x3300];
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

fn pads(id: u16) -> Option<[u8; 6]> {
    let kit = Kit::from_id(id)?;
    Some(kit.lanes(match kit {
        Kit::Tr808 => Drum808::ALL.map(Drum808::midi_note),
        Kit::Tr909 => Drum909::ALL.map(Drum909::midi_note),
    }))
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

    pub(crate) fn decode(input: &[u8]) -> Option<Self> {
        let (song, steps) = bank::read_song(input)?;
        let mut bank = Self {
            song,
            bars: BTreeMap::new(),
        };
        bank::visit_bars(steps, |id, record| {
            bank.bars.insert(id, record.to_vec());
        })?;
        Some(bank)
    }

    pub(crate) fn encode(&self) -> io::Result<Vec<u8>> {
        let mut song = [0; bank::MAX_SONG_LEN];
        let len = bank::write_song(&self.song, &mut song).ok_or_else(invalid)?;
        let mut bytes = song[..len].to_vec();
        for record in self.bars.values() {
            bytes.extend(record);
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
        let mut steps = [NativeStep::EMPTY; 16];
        if let Some(bytes) = self.bars.get(&id) {
            bank::read_bar_steps(|i| bytes.get(i).copied(), pads(id), 0, &mut steps)
                .ok_or_else(invalid)?;
        }
        Ok(steps)
    }

    fn slots(&self) -> io::Result<Vec<Vec<Grid>>> {
        let mut banks = Vec::new();
        for (track, bank) in crate::patterns::banks().into_iter().enumerate() {
            let mut slots = Vec::new();
            for (slot, clip) in bank.clips.into_iter().enumerate() {
                let mut grid = Grid {
                    drums: if track >= 2 {
                        vec![DrumStep::INHERIT; clip.steps.len()]
                    } else {
                        Vec::new()
                    },
                    notes: clip.steps,
                    slide: clip.slide,
                };
                for bar in 0..grid.notes.len() / 16 {
                    for (step, edit) in self
                        .steps(bar_id(track, slot, bar))?
                        .into_iter()
                        .enumerate()
                    {
                        if !edit.edited() {
                            continue;
                        }
                        let index = bar * 16 + step;
                        let notes = &mut grid.notes[index];
                        if let Some(kit) = Kit::from_id(RACK[track]) {
                            for (saved, voice) in
                                kit.lanes([0, 1, 2, 3, 4, 5]).into_iter().enumerate()
                            {
                                grid.drums[index].lanes[voice] = edit.drum_edit(saved);
                            }
                        } else {
                            notes.clear();
                            for note in edit.notes() {
                                notes.push(note).map_err(|_| invalid())?;
                            }
                        }
                        if track < 2
                            && let Some(slide) = edit.slide()
                        {
                            let prev = (index + grid.slide.len() - 1) % grid.slide.len();
                            grid.slide[prev] = slide;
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
                let current = editor.snapshot_slot(node, slot).ok_or_else(invalid)?;
                let mut saved = current.clone();
                saved.original = slot;
                let n = grid.notes.len();
                saved.steps.resize(saved.steps.len().max(n), Step::new());
                saved.slide.resize(saved.steps.len(), false);
                saved.slide[..n].copy_from_slice(&grid.slide);
                if grid.drums.is_empty() {
                    saved.steps[..n].clone_from_slice(&grid.notes);
                } else {
                    for (index, edits) in grid.drums.into_iter().enumerate() {
                        editor.set_snapshot_drum_step(node, &mut saved, index, edits)?;
                    }
                }
                if saved != current {
                    changes.push((node, slot, saved));
                }
            }
        }
        editor.import_slots(changes, self.arrangement(nodes)?)
    }

    pub(crate) fn capture(&self, editor: &Editor, nodes: [u8; 4]) -> io::Result<Self> {
        let mut bank = self.with_song(editor, nodes)?;
        for (track, (slots, node)) in self.slots()?.into_iter().zip(nodes).enumerate() {
            for (slot, grid) in slots.into_iter().enumerate() {
                let slot_index = u8::try_from(slot).map_err(|_| invalid())?;
                let live = editor.slot_pattern(node, slot_index).ok_or_else(invalid)?;
                let count = grid.notes.len();
                let rest = Step::new();
                for bar in 0..count / 16 {
                    let id = bar_id(track, slot, bar);
                    let mut steps = self.steps(id)?;
                    let mut changed = false;
                    for (i, step) in steps.iter_mut().enumerate() {
                        let index = bar * 16 + i;
                        let prev = (index + count - 1) % count;
                        let notes = live.steps.get(index).unwrap_or(&rest);
                        let old = &grid.notes[index];
                        if let Some(kit) = Kit::from_id(id) {
                            let overrides = editor
                                .drum_step_for_export(node, slot_index, index)
                                .ok_or_else(invalid)?;
                            for (v, edit) in kit.lanes(overrides.lanes).into_iter().enumerate() {
                                if step.drum_edit(v) != edit {
                                    changed = true;
                                    step.set_drum_edit(v, edit);
                                }
                            }
                        } else {
                            let incoming =
                                live.slide.get(prev).copied().unwrap_or(false) != grid.slide[prev];
                            let outgoing = live.slide.get(index).copied().unwrap_or(false)
                                != grid.slide[index];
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
                                velocity =
                                    u8::from(live.slide.get(prev).copied().unwrap_or(false)) << 7;
                                if outgoing {
                                    pitch =
                                        u8::from(live.slide.get(index).copied().unwrap_or(false))
                                            << 7;
                                }
                            }
                            if let Some(n) = notes.first() {
                                pitch |= n.number;
                                velocity |= n.velocity;
                            }
                            let generated =
                                step.mask & bank::GENERATED != 0 || incoming || outgoing;
                            step.mask = bank::EDITED
                                | (u8::from(generated) << 6)
                                | u8::from(!notes.is_empty() || pitch != 0 || velocity != 0);
                            step.notes[0] = u16::from_le_bytes([pitch, velocity]);
                        }
                    }
                    if changed {
                        let mut bytes = [0; bank::MAX_BAR_BYTES];
                        let len =
                            bank::write_bar(id, pads(id), |i| steps[usize::from(i)], &mut bytes)
                                .ok_or_else(invalid)?;
                        if len == 0 {
                            bank.bars.remove(&id);
                        } else {
                            bank.bars.insert(id, bytes[..len].to_vec());
                        }
                    }
                }
            }
        }
        Ok(bank)
    }

    pub(crate) fn with_song(&self, editor: &Editor, nodes: [u8; 4]) -> io::Result<Self> {
        let mut bank = self.clone();
        if let Some(song) = editor.arrangement() {
            bank.song = translate_song(&song, |scene| native_scene(&scene, nodes))?;
        }
        Ok(bank)
    }
}
struct Grid {
    notes: Vec<Step>,
    slide: Vec<bool>,
    drums: Vec<DrumStep<6>>,
}
fn bar_id(track: usize, slot: usize, bar: usize) -> u16 {
    let slot = u8::try_from(slot).expect("factory slot index");
    let bar = u8::try_from(bar).expect("factory bar index");
    RACK[track] | u16::from(bank::bar_key(slot, bar).expect("valid factory slot and bar"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use wavegraph::{Host, Note, OutputMode, RACK_3389};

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
        let mut bytes = [0; 34];
        bytes[..2].copy_from_slice(&(id | 0x8000).to_le_bytes());
        bytes[2..6].copy_from_slice(&[0x18, 79, 0x24, 103]);
        let bank = Bank::decode(&bytes).expect("packed bar");
        let steps = bank.steps(id).expect("decoded steps");
        for (index, hits) in [(0, [(3, 42), (4, 46)]), (1, [(2, 39), (5, 56)])] {
            for (lane, key) in hits {
                assert_eq!(steps[index].notes[lane].to_le_bytes()[0], key);
                assert_eq!(
                    Kit::Tr808.lanes(Drum808::ALL)[lane],
                    Drum808::from_midi_note(key).expect("808 voice")
                );
            }
        }
        let mut encoded = [0; 34];
        assert_eq!(
            bank::write_bar(id, pads(id), |i| steps[usize::from(i)], &mut encoded),
            Some(bytes.len())
        );
        assert_eq!(encoded, bytes);
        assert_eq!(Drum808::from_midi_note(Drum909::Ride.midi_note()), None);
        assert_eq!(Drum909::from_midi_note(Drum808::Cowbell.midi_note()), None);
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
        let round_trip = Bank::decode(&edited).ok_or_else(invalid)?;
        original.apply(&mut editor, nodes)?;
        round_trip.apply(&mut editor, nodes)?;
        assert_eq!(
            editor.slot_pattern(nodes[3], 0).expect("909").steps[0].as_slice(),
            &[alt]
        );
        host.shutdown()
    }

    #[test]
    fn editing_cowbell_velocity_changes_one_byte_of_a_received_fm1_bank() -> io::Result<()> {
        let original = [
            0x10, 0x02, 3, 0, 0xc1, 0xad, 100, 0xc1, 47, 0xe4, // tied 303 phrase with slide
            0x10, 0x0a, 2, 0, 0x81, 60, 77, // FM-1 House m7 sampler
            0x10, 0x24, 1, 0, 0xa0, 0x20, 56, 80, // replace just the 808 cowbell
        ];
        assert!(Bank::decode(&original[..original.len() - 1]).is_none());
        let received = Bank::decode(&original).ok_or_else(invalid)?;
        let (host, mut editor) = Host::start_with_track_banks(
            RACK_3389,
            122,
            OutputMode::Headless,
            crate::patterns::banks(),
        )?;
        let nodes = crate::patterns::TRACKS
            .map(|id| editor.track_binding(id).expect("bound rack track").voice);
        received.apply(&mut editor, nodes)?;
        let mut hits = editor.slot_pattern(nodes[2], 0).ok_or_else(invalid)?.steps[0].clone();
        let cowbell = hits
            .iter_mut()
            .find(|n| n.number == Drum808::Cowbell.midi_note())
            .ok_or_else(invalid)?;
        assert_eq!(cowbell.velocity, 80);
        cowbell.velocity = 113;
        editor.set_slot_step(nodes[2], 0, 0, &hits)?;
        let outgoing = received.capture(&editor, nodes)?;
        let mut device = received;
        device.merge(&outgoing, true);
        let mut expected = original;
        *expected.last_mut().expect("cowbell velocity") = 113;
        assert_eq!(device.encode()?, expected);
        host.shutdown()
    }

    #[test]
    fn panel_erases_and_restores_one_voice_through_a_native_bank_round_trip() -> io::Result<()> {
        use crate::panel::Panel;
        use wavegraph_sequencer::drum::DrumEdit;
        use winit::keyboard::{KeyCode, ModifiersState};

        let mut banks = crate::patterns::banks();
        let clip = &mut banks[3].clips[0];
        let snare = Note {
            number: 40,
            velocity: 99,
        };
        let hat = Note {
            number: 42,
            velocity: 61,
        };
        clip.steps[0] = Step::from_slice(&[snare, hat]).map_err(|_| invalid())?;
        use wavegraph::{ClipEvent, MidiMessage};
        clip.events = [
            (1, MidiMessage::On(snare)),
            (2, MidiMessage::On(hat)),
            (3, MidiMessage::Off(42)),
            (5, MidiMessage::Control(20, 76)),
            (
                5,
                MidiMessage::On(Note {
                    number: 42,
                    velocity: 111,
                }),
            ),
            (7, MidiMessage::Off(42)),
            (9, MidiMessage::Off(40)),
        ]
        .map(|(tick, message)| ClipEvent { tick, message })
        .to_vec();
        let (host, mut editor) =
            Host::start_with_track_banks(RACK_3389, 122, OutputMode::Headless, banks)?;
        let nodes =
            crate::patterns::TRACKS.map(|id| editor.track_binding(id).expect("rack track").voice);
        let mut panel = Panel::new(&editor).map_err(io::Error::other)?;
        let empty = ModifiersState::empty();
        // Shift-Tab from the first bass line selects the 909, Down selects its snare.
        assert!(panel.key(KeyCode::Tab, ModifiersState::SHIFT, &mut editor));
        assert!(panel.key(KeyCode::ArrowDown, empty, &mut editor));
        assert!(panel.key(KeyCode::Delete, empty, &mut editor));
        assert_eq!(
            editor.slot_pattern(nodes[3], 0).expect("909").steps[0].as_slice(),
            &[hat]
        );
        let original = Bank::default();
        let erased =
            Bank::decode(&original.capture(&editor, nodes)?.encode()?).ok_or_else(invalid)?;
        let id = bar_id(3, 0, 0);
        assert_eq!(erased.steps(id)?[0].mask, bank::EDITED | 2);
        assert!(panel.key(KeyCode::Backspace, ModifiersState::SHIFT, &mut editor));
        erased.apply(&mut editor, nodes)?;
        assert_eq!(
            editor.drum_step(nodes[3], 0, 0).expect("909").lanes[1],
            DrumEdit::Erase
        );
        assert!(panel.key(KeyCode::Delete, ModifiersState::SHIFT, &mut editor));
        let restored =
            Bank::decode(&erased.capture(&editor, nodes)?.encode()?).ok_or_else(invalid)?;
        assert!(!restored.bars.contains_key(&id));
        // An explicitly written hit can look identical to the original grid.
        editor.set_drum_edit(nodes[3], 0, 0, 38, DrumEdit::Hit(snare))?;
        let written =
            Bank::decode(&original.capture(&editor, nodes)?.encode()?).ok_or_else(invalid)?;
        assert_eq!(written.steps(id)?[0].drum_edit(1), DrumEdit::Hit(snare));
        restored.apply(&mut editor, nodes)?;
        assert_eq!(
            editor.slot_pattern(nodes[3], 0).expect("909").steps[0].as_slice(),
            &[snare, hat]
        );
        assert_eq!(editor.drum_step(nodes[3], 0, 0), Some(DrumStep::INHERIT));
        written.apply(&mut editor, nodes)?;
        assert_eq!(
            editor.drum_step(nodes[3], 0, 0).expect("909").lanes[1],
            DrumEdit::Hit(snare)
        );
        host.shutdown()
    }

    #[test]
    fn native_bank_round_trips_a_short_drum_copy_over_a_longer_slot() -> io::Result<()> {
        use wavegraph_sequencer::drum::DrumEdit;

        let (host, mut editor) = Host::start_with_track_banks(
            RACK_3389,
            122,
            OutputMode::Headless,
            crate::patterns::banks(),
        )?;
        let nodes =
            crate::patterns::TRACKS.map(|id| editor.track_binding(id).expect("rack voice").voice);
        let kit = nodes[3];
        let long = editor.snapshot_slot(kit, 0).expect("four bars");
        let (index, lane) = long
            .steps
            .iter()
            .enumerate()
            .skip(16)
            .find_map(|(i, step)| {
                Some((i, Drum909::from_midi_note(step.first()?.number)? as usize))
            })
            .expect("a later factory strike");
        let hit = DrumEdit::Hit(Note {
            number: 40,
            velocity: 99,
        });
        editor.set_drum_edit(kit, 2, 0, 38, hit)?;
        let short = editor.snapshot_slot(kit, 2).expect("one bar");
        editor.replace_slot(kit, 0, &short, false)?;
        let wire = Bank::default().capture(&editor, nodes)?;
        assert_eq!(wire.steps(bar_id(3, 0, 0))?[0].drum_edit(1), hit);
        assert_eq!(
            wire.steps(bar_id(3, 0, index / 16))?[index % 16].drum_edit(lane),
            DrumEdit::Erase
        );
        let received = Bank::decode(&wire.encode()?).ok_or_else(invalid)?;
        received.apply(&mut editor, nodes)?;
        let saved = editor.snapshot_slot(kit, 0).expect("received");
        assert_eq!(saved.original, 0);
        assert_eq!(saved.loop_steps, short.loop_steps);
        assert_eq!(editor.drum_step(kit, 0, 0).expect("snare").lanes[1], hit);
        assert_eq!(
            editor.drum_step(kit, 0, index).expect("tail").lanes[lane],
            DrumEdit::Erase
        );
        assert_eq!(editor.snapshot_slot(kit, 2), Some(short));
        assert_eq!(received.capture(&editor, nodes)?.encode()?, wire.encode()?);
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
        assert!(bank::read_song(b"\0\0S1\x0c\0\0\0\0\0\0\0\0\0\0\0\x01\x21").is_none());
    }
}
