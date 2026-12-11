//! Desktop project snapshots, independent of the firmware's pattern bank format.
mod automation;
mod wav;
#[cfg(test)]
pub(super) use automation::write as write_events_for_test;
pub(super) mod wire;
pub(crate) use wav::{export, write_file};

use super::{Panel, song::Source};
use crate::{patterns::TRACKS, sync::Bank};
use alloc::sync::Arc;
use std::{
    fs::File,
    io::{self, Read},
    path::Path,
};
use wavegraph::{
    ClipEvent, Editor, LoopBars, OutputMode, PatternClip, RACK_3389, Session, SlotSnapshot,
    TrackBank,
};
use wavegraph_303::Parameter;
use wavegraph_909::{Parameter as DrumDial, Setting};
use wavegraph_patterns::bank::Scene;
use wire::{Reader, Writer, invalid};

const MAGIC: &[u8; 8] = b"WG338PRJ";
const VERSION: u16 = 4;
// Loop lengths are 1..=64. In v3 the high bit introduces one override mask per grid step.
const HAS_DRUM_MASKS: u8 = 0x80;
const SLOTS: usize = crate::patterns::NAMES.len();
const LIMIT: usize = 8 * 1024 * 1024;

#[derive(PartialEq, Eq)]
pub(crate) struct Project(pub Vec<u8>);
pub(crate) struct Opened {
    pub session: Session,
    pub editor: Editor,
    pub panel: Panel,
}

fn scene_bytes(scene: Scene) -> [u8; 8] {
    let mut bytes = [0; 8];
    bytes[..4].copy_from_slice(&scene.slots());
    bytes[4..].copy_from_slice(&scene.enabled().map(u8::from));
    bytes
}

impl Panel {
    #[cfg(test)]
    pub(crate) fn project(&self, editor: &Editor) -> io::Result<Project> {
        self.project_with_scene(editor, self.current_scene(editor))
            .map(|(project, _)| project)
    }

    pub(crate) fn project_for_comparison(&self, editor: &Editor) -> io::Result<Project> {
        let scene = self
            .files
            .manual_scene
            .unwrap_or_else(|| self.current_scene(editor));
        self.project_with_scene(editor, scene)
            .map(|(project, _)| project)
    }

    pub(crate) fn file_snapshot(
        &self,
        editor: &Editor,
        action: super::FileAction,
    ) -> io::Result<(Project, Option<Project>)> {
        let scene = self.current_scene(editor);
        let (project, offset) = self.project_with_scene(editor, scene)?;
        // Save the sounding combination to disk. For comparisons after a song
        // launch, substitute the last deliberate selection at the same instant.
        let baseline = self
            .files
            .manual_scene
            .filter(|manual| action == super::FileAction::Save && *manual != scene)
            .map(|manual| {
                let mut bytes = project.0.clone();
                let scene = scene_bytes(manual);
                bytes[offset..offset + scene.len()].copy_from_slice(&scene);
                Project(bytes)
            });
        Ok((project, baseline))
    }

    fn project_with_scene(&self, editor: &Editor, scene: Scene) -> io::Result<(Project, usize)> {
        if !editor.can_save_arrangement() {
            return Err(io::Error::other(
                "Finish recording before saving or exporting",
            ));
        }
        let mut out = Writer::default();
        out.0.extend(MAGIC);
        // Use the oldest format that represents this project without losing edits.
        let mut version = 2_u16;
        out.word(version);
        out.word(editor.tempo());
        let (first, last) = self.sync.loop_bars.bounds(0);
        out.byte(first);
        out.byte(last);
        out.flag(self.sync.loop_enabled);
        out.flag(self.sync.source == Source::Song);
        let scene_offset = out.0.len();
        out.0.extend(scene_bytes(scene));
        let bank = self
            .sync
            .bank
            .with_song(editor, self.voice_nodes())?
            .encode()?;
        out.0.extend(
            u32::try_from(bank.len())
                .map_err(|_| invalid())?
                .to_le_bytes(),
        );
        out.0.extend(bank);
        for (track, source) in self.sources.iter().enumerate() {
            for slot in 0..SLOTS as u8 {
                let state = editor
                    .snapshot_slot(self.voice_nodes()[track], slot)
                    .ok_or_else(invalid)?;
                let clip = source.clips.get(usize::from(slot)).ok_or_else(invalid)?;
                out.grid(&clip.steps, &clip.slide);
                out.word(u16::try_from(clip.events.len()).map_err(|_| invalid())?);
                for e in &clip.events {
                    out.word(e.tick);
                    out.0.extend(e.message.encode(0).ok_or_else(invalid)?);
                }
                out.grid(&state.steps, &state.slide);
                out.byte(state.original);
                if state.drum_masks.iter().any(|&mask| mask != 0) {
                    version = 3;
                    out.byte(state.loop_steps | HAS_DRUM_MASKS);
                    out.0.extend(state.drum_masks);
                } else {
                    out.byte(state.loop_steps);
                }
            }
        }
        let playback = editor.playback();
        for t in 0..2 {
            let sound = playback
                .bass_performance(self.voice_nodes()[t])
                .ok_or_else(invalid)?;
            for parameter in Parameter::ALL {
                out.bass(sound.base().message(parameter))?;
            }
            out.byte(
                self.bass[t]
                    .preset
                    .and_then(|p| {
                        wavegraph_303::FactoryPreset::ALL
                            .iter()
                            .position(|&v| v == p)
                    })
                    .map_or(255, |i| i as u8),
            );
        }
        let kit = playback
            .instrument_controls(self.voice_nodes()[2])
            .ok_or_else(invalid)?;
        for control in wavegraph_808::TIMBRE_DIALS {
            let value = kit.value(control.id).ok_or_else(invalid)?;
            out.byte(wavegraph::catalog::instrument::byte(value, 127).ok_or_else(invalid)?);
        }
        let kit = playback
            .tr909_controls(self.voice_nodes()[3])
            .ok_or_else(invalid)?;
        for d in DrumDial::ALL {
            match kit.setting(d) {
                Setting::KickTuneHz(v) => out.float(v),
                Setting::KickDecay(v) | Setting::SnareDecay(v) | Setting::ClapDecay(v) => {
                    out.byte(v)
                }
            }
        }
        for track in &self.tracks[2..] {
            let sound = playback
                .instrument_controls(track.binding.voice)
                .ok_or_else(invalid)?;
            for cc in wavegraph::rack::DRUM_GAIN_CCS {
                let level = sound.value(u16::from(cc)).ok_or_else(invalid)?;
                out.byte(wavegraph::catalog::instrument::byte(level, 127).ok_or_else(invalid)?);
            }
        }
        self.devices.write_project(&mut out);
        automation::write(&mut out, &editor.take_events(), self.voice_nodes())?;
        let amount = editor.shuffle_amount();
        let mut enabled = [false; TRACKS.len()];
        for (flag, track) in enabled.iter_mut().zip(TRACKS) {
            *flag = editor.track_shuffle(track).ok_or_else(invalid)?;
        }
        if amount != 0 || enabled.contains(&true) {
            version = 4;
            out.byte(amount);
            for flag in enabled {
                out.flag(flag);
            }
        }
        out.0[MAGIC.len()..MAGIC.len() + 2].copy_from_slice(&version.to_le_bytes());
        Ok((Project(out.0), scene_offset))
    }
}

impl Project {
    pub(crate) fn read(path: &Path) -> io::Result<Self> {
        let mut data = Vec::new();
        File::open(path)?
            .take((LIMIT + 1) as u64)
            .read_to_end(&mut data)?;
        if data.len() > LIMIT {
            return Err(invalid());
        }
        Ok(Self(data))
    }

    /// Build a separate stopped graph. Any parse or DSP error leaves the live rack intact.
    pub(crate) fn open(&self, mode: OutputMode) -> io::Result<Opened> {
        let mut r = Reader(&self.0);
        let signature = r.bytes(8)?;
        let version = r.word()?;
        if signature != MAGIC || !(1..=VERSION).contains(&version) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Unsupported WG-338 project format",
            ));
        }
        let tempo = r.word()?;
        let locators = LoopBars::new(r.byte()?, r.byte()?).ok_or_else(invalid)?;
        let repeat = r.flag()?;
        let song = r.flag()?;
        let slots = r.array()?;
        let scene =
            Scene::new(slots, [r.flag()?, r.flag()?, r.flag()?, r.flag()?]).ok_or_else(invalid)?;
        let size = u32::from_le_bytes(r.array()?) as usize;
        let bank = Bank::decode(r.bytes(size)?).ok_or_else(invalid)?;
        let mut banks = Vec::new();
        let mut edits = Vec::new();
        for track in TRACKS {
            let mut clips = Vec::with_capacity(SLOTS);
            for _ in 0..SLOTS {
                let (steps, slide) = r.grid()?;
                let count = usize::from(r.word()?);
                let mut events = Vec::with_capacity(count);
                for _ in 0..count {
                    events.push(ClipEvent {
                        tick: r.word()?,
                        message: r.midi()?,
                    });
                }
                clips.push(PatternClip {
                    steps,
                    slide,
                    events,
                });
                let (steps, slide) = r.grid()?;
                let original = r.byte()?;
                let length = r.byte()?;
                let (loop_steps, drum_masks) = if version >= 3 && length & HAS_DRUM_MASKS != 0 {
                    (length & !HAS_DRUM_MASKS, r.bytes(steps.len())?.to_vec())
                } else {
                    (length, Vec::new())
                };
                edits.push(SlotSnapshot {
                    original,
                    steps,
                    slide,
                    loop_steps,
                    drum_masks,
                });
            }
            banks.push(TrackBank { track, clips });
        }
        let (mut session, mut editor) =
            Session::with_track_banks(wavegraph::compile(RACK_3389)?, tempo, mode, banks.clone())?;
        let mut panel = Panel::new(&editor).map_err(io::Error::other)?;
        panel.sources = Arc::new(banks);
        for (node, track) in panel
            .voice_nodes()
            .into_iter()
            .zip(edits.as_chunks::<SLOTS>().0)
        {
            for (slot, saved) in track.iter().enumerate() {
                editor.replace_slot(node, slot as u8, saved, false)?;
            }
            drain(&mut session)?;
        }
        panel.sync.bank = bank;
        panel.ensure_arrangement(&mut editor)?;
        panel.sync.received_take = panel.sync.bank.song.take.bars > 0;
        panel.set_loop(repeat, locators, &mut editor)?;
        panel.select_source(
            if song { Source::Song } else { Source::Pattern },
            &mut editor,
        )?;
        panel.recall(&mut editor, scene)?;
        for (t, track) in TRACKS[..2].iter().enumerate() {
            for parameter in Parameter::ALL {
                let message = r.bass()?;
                if Parameter::from_message(message) != Some(parameter) {
                    return Err(invalid());
                }
                editor.set_track_303_parameter(*track, message)?;
            }
            panel.bass[t].preset = match r.byte()? {
                255 => None,
                i => Some(
                    *wavegraph_303::FactoryPreset::ALL
                        .get(usize::from(i))
                        .ok_or_else(invalid)?,
                ),
            };
            drain(&mut session)?;
        }
        for k in &mut panel.tracks[2].knobs {
            let value = r.byte()?;
            editor.set_track_control(TRACKS[2], k.cc, value)?;
            k.position = f32::from(value);
        }
        let kit = panel.tracks[3].binding.instrument;
        for setting in [
            Setting::KickTuneHz(r.float()?),
            Setting::KickDecay(r.byte()?),
            Setting::SnareDecay(r.byte()?),
            Setting::ClapDecay(r.byte()?),
        ] {
            editor.set_instrument_909_parameter(kit, setting)?;
        }
        for (track, gains) in TRACKS[2..].iter().zip(&mut panel.drum_gains) {
            *gains = r.array()?;
            for (cc, &value) in wavegraph::rack::DRUM_GAIN_CCS.zip(gains.iter()) {
                editor.set_track_control(*track, cc, value)?;
            }
        }
        drain(&mut session)?;
        panel
            .devices
            .read_project(&mut r, &editor, &mut session, panel.layout)?;
        if version >= 2 {
            editor.set_take_events(automation::read(&mut r, panel.voice_nodes())?)?;
        }
        if version >= 4 {
            let amount = r.byte()?;
            if amount > wavegraph_sequencer::Shuffle::MAX {
                return Err(invalid());
            }
            editor.set_shuffle_amount(amount)?;
            for track in TRACKS {
                editor.set_track_shuffle(track, r.flag()?)?;
            }
        }
        if !r.0.is_empty() {
            return Err(invalid());
        }
        drain(&mut session)?;
        let playback = editor.playback();
        panel.sync_playback(&mut editor, &playback);
        Ok(Opened {
            session,
            editor,
            panel,
        })
    }
}

/// Apply the queued project edits and publish their state before reading it back.
pub(super) fn drain(session: &mut Session) -> io::Result<()> {
    session.render_block()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use wavegraph::{Host, MidiMessage, Note, Step};
    use wavegraph_sequencer::drum::DrumEdit;

    fn snare_onset(wav: &[u8]) -> usize {
        wav[44..]
            .as_chunks::<6>()
            .0
            .iter()
            .position(|&[lo, mid, hi, ..]| {
                i32::from_le_bytes([0, lo, mid, hi]).unsigned_abs() > 1 << 20
            })
            .expect("audible snare")
    }

    #[test]
    fn project_shuffle_moves_the_same_offbeat_in_playback_and_export() -> io::Result<()> {
        let mut banks = crate::patterns::banks();
        let clip = &mut banks[3].clips[0];
        let snare = Note {
            number: 40,
            velocity: 99,
        };
        clip.steps.fill(Step::new());
        clip.steps[1].push(snare).map_err(|_| invalid())?;
        clip.events = vec![
            ClipEvent {
                tick: 8,
                message: MidiMessage::On(snare),
            },
            ClipEvent {
                tick: 16,
                message: MidiMessage::Off(snare.number),
            },
        ];
        let (mut session, mut editor) = Session::with_track_banks(
            wavegraph::compile(RACK_3389)?,
            300,
            OutputMode::Headless,
            banks.clone(),
        )?;
        let mut panel = Panel::new(&editor).map_err(io::Error::other)?;
        panel.sources = Arc::new(banks);
        panel.set_loop(false, LoopBars::new(1, 1).expect("one bar"), &mut editor)?;
        panel.recall(
            &mut editor,
            Scene::new([0; 4], [false, false, false, true]).expect("solo 909"),
        )?;
        drain(&mut session)?;

        let straight = panel.project(&editor)?;
        assert_eq!(straight.0[8..10], 2_u16.to_le_bytes());
        let mut straight_wav = Vec::new();
        export(&straight, &mut straight_wav)?;
        assert!(snare_onset(&straight_wav).abs_diff(2_205) < 16);

        editor.set_shuffle_amount(100)?;
        let enabled = [true, false, false, true];
        for (track, flag) in TRACKS.into_iter().zip(enabled) {
            editor.set_track_shuffle(track, flag)?;
        }
        drain(&mut session)?;
        let shuffled = panel.project(&editor)?;
        assert_eq!(shuffled.0[8..10], 4_u16.to_le_bytes());
        let mut opened = shuffled.open(OutputMode::Headless)?;
        assert_eq!(opened.editor.shuffle_amount(), 100);
        assert_eq!(
            TRACKS.map(|track| opened.editor.track_shuffle(track)),
            enabled.map(Some)
        );
        assert_eq!(opened.panel.project(&opened.editor)?.0, shuffled.0);

        let mut wav = Vec::new();
        export(&shuffled, &mut wav)?;
        assert_eq!(wav.len(), straight_wav.len());
        // At 300 BPM a swung sixteenth falls two thirds into the 4,410-frame pair.
        assert!(snare_onset(&wav).abs_diff(2_940) < 16);
        opened.editor.control().send(wavegraph::MidiCommand::Play)?;
        let mut frames = wav[44..].as_chunks::<6>().0.iter();
        while !frames.as_slice().is_empty() {
            let (block, _) = opened.session.render_block()?;
            for ([left, right], frame) in block.into_iter().zip(frames.by_ref()) {
                assert_eq!(&frame[..3], &left.to_le_bytes()[..3]);
                assert_eq!(&frame[3..], &right.to_le_bytes()[..3]);
            }
        }
        Ok(())
    }

    #[test]
    fn copied_drum_overrides_survive_reopen_and_reach_the_wav() -> io::Result<()> {
        let mut banks = crate::patterns::banks();
        let snare = Note {
            number: 40,
            velocity: 99,
        };
        let clip = &mut banks[3].clips[0];
        clip.steps.fill(Step::new());
        clip.steps[0].push(snare).map_err(|_| invalid())?;
        clip.events = vec![
            ClipEvent {
                tick: 3,
                message: MidiMessage::On(snare),
            },
            ClipEvent {
                tick: 9,
                message: MidiMessage::Off(40),
            },
        ];
        let (mut session, mut editor) = Session::with_track_banks(
            wavegraph::compile(RACK_3389)?,
            300,
            OutputMode::Headless,
            banks.clone(),
        )?;
        let mut panel = Panel::new(&editor).map_err(io::Error::other)?;
        panel.sources = Arc::new(banks);
        let kit = panel.voice_nodes()[3];
        panel.set_loop(false, LoopBars::new(1, 1).expect("one bar"), &mut editor)?;
        panel.recall(
            &mut editor,
            Scene::new([0; 4], [false, false, false, true]).expect("solo 909"),
        )?;
        editor.set_drum_edit(kit, 0, 0, 38, DrumEdit::Hit(snare))?;
        editor.set_drum_edit(kit, 0, 0, 51, DrumEdit::Erase)?;
        let copied = editor.snapshot_slot(kit, 0).expect("source");
        editor.set_drum_edit(kit, 1, 1, 42, DrumEdit::Erase)?;
        let previous = editor.snapshot_slot(kit, 1);
        let keys = panel.artwork;
        for key in [keys.duplicate_key(3), keys.bank_key(3, 1)] {
            assert!(panel.press_bank(3, key.x + 1., key.y + 1., &mut editor));
        }
        drain(&mut session)?;
        let project = panel.project(&editor)?;
        assert_eq!(project.0[8..10], 3_u16.to_le_bytes());
        let undo = keys.undo_copy_key(3);
        assert!(panel.press_bank(3, undo.x + 1., undo.y + 1., &mut editor));
        assert_eq!(editor.snapshot_slot(kit, 1), previous);
        let mut opened = project.open(OutputMode::Headless)?;
        assert_eq!(opened.editor.snapshot_slot(kit, 1), Some(copied.clone()));
        let edits = opened.editor.drum_step(kit, 1, 0).expect("saved step");
        assert_eq!(
            edits.lanes[wavegraph_909::Voice::Snare as usize],
            DrumEdit::Hit(snare)
        );
        assert_eq!(
            edits.lanes[wavegraph_909::Voice::Ride as usize],
            DrumEdit::Erase
        );
        opened
            .editor
            .set_drum_edit(kit, 1, 0, 38, DrumEdit::Inherit)?;
        assert_eq!(
            opened.editor.slot_pattern(kit, 1).expect("copy").steps[0].as_slice(),
            &[snare]
        );
        assert_eq!(opened.editor.snapshot_slot(kit, 0), Some(copied));
        let mut quantized = Vec::new();
        let mut inherited = Vec::new();
        export(&project, &mut quantized)?;
        export(&opened.panel.project(&opened.editor)?, &mut inherited)?;
        assert_eq!(quantized.len(), inherited.len());
        // At 300 BPM, three ticks of the 32-PPQN clock are 826.875 samples.
        let grid = snare_onset(&quantized);
        let original = snare_onset(&inherited);
        assert!(
            grid < 16 && (820..=834).contains(&original),
            "snare onsets at {grid} and {original}"
        );
        Ok(())
    }

    #[test]
    fn reopens_variations_scenes_native_controls_and_audible_four_bar_wav() -> io::Result<()> {
        let (host, mut editor) = Host::start_with_track_banks(
            RACK_3389,
            300,
            OutputMode::Headless,
            crate::patterns::banks(),
        )?;
        let mut panel = Panel::new(&editor).map_err(io::Error::other)?;
        let node = panel.voice_nodes()[0];
        let mut copy = editor
            .snapshot_slot(node, 0)
            .expect("valid project fixture");
        copy.loop_steps = 29;
        copy.steps[0][0] = Note {
            number: 46,
            velocity: 106,
        };
        editor.replace_slot(node, 1, &copy, true)?;
        panel.sync.bank.song.scenes[1] = panel.current_scene(&editor);
        panel.sync.bank.song.take.initial = panel.current_scene(&editor);
        panel.sync.bank.song.take.bars = 4;
        panel.sync.bank.song.take.set_launch(2, Some(1));
        panel.select_source(Source::Song, &mut editor)?;
        panel.set_loop(
            false,
            LoopBars::new(1, 4).expect("valid project fixture"),
            &mut editor,
        )?;
        editor.set_track_303_parameter(TRACKS[0], wavegraph_303::Message::CutoffHz(765.4321))?;
        // Project capture also follows edits from outside the window, even before it redraws.
        editor.set_track_control(TRACKS[2], 16, 23)?;
        editor.set_track_control(TRACKS[2], 20, 37)?;
        panel
            .devices
            .set_field(super::super::devices::Group::Level(0), 0, 73, &editor)?;
        host.runtime().block_on(editor.submitted_edits()?)?;
        let project = panel.project(&editor)?;
        let path =
            std::env::temp_dir().join(format!("wg338-roundtrip-{}.wg338", std::process::id()));
        use std::io::Write;
        write_file(&path, |w| w.write_all(&project.0))?;
        host.shutdown()?;
        let failed = write_file(&path, |w| {
            w.write_all(b"incomplete")?;
            Err(io::Error::other("interrupted write"))
        });
        assert!(failed.is_err());
        let disk = Project::read(&path)?;
        std::fs::remove_file(path)?;
        let mut opened = disk.open(OutputMode::Headless)?;
        let drums = opened.editor.playback();
        let sound = drums
            .instrument_controls(opened.panel.voice_nodes()[2])
            .expect("808");
        assert_eq!(sound.value(16), Some(23.));
        assert_eq!(sound.value(20), Some(37.));
        assert_eq!(
            opened
                .editor
                .arrangement()
                .expect("valid project fixture")
                .take
                .bars,
            4
        );
        assert_eq!(opened.editor.selected_slot(node), Some(1));
        assert_eq!(
            opened
                .editor
                .snapshot_slot(node, 1)
                .expect("valid project fixture"),
            copy
        );
        assert_eq!(opened.editor.slot_loop_steps(node, 1), Some(29));
        assert_eq!(
            opened
                .editor
                .playback()
                .bass_performance(node)
                .expect("valid project fixture")
                .base()
                .cutoff_hz,
            765.4321
        );
        assert_eq!(opened.panel.project(&opened.editor)?.0, project.0);
        let mut audio = Vec::new();
        export(&project, &mut audio)?;
        assert_eq!(&audio[..4], b"RIFF");
        assert_eq!(&audio[22..24], &2_u16.to_le_bytes());
        assert_eq!(&audio[34..36], &24_u16.to_le_bytes());
        assert_eq!(audio.len(), 44 + 4 * 35_280 * 6);
        assert!(audio[44..].iter().any(|&b| b != 0));
        opened.panel.set_loop(
            false,
            LoopBars::new(2, 3).expect("valid project fixture"),
            &mut opened.editor,
        )?;
        let mut excerpt = Vec::new();
        export(&opened.panel.project(&opened.editor)?, &mut excerpt)?;
        assert_eq!(excerpt.len(), 44 + 2 * 35_280 * 6);
        let (excerpt_frames, _) = excerpt[44..].as_chunks::<6>();
        let (full_frames, _) = audio[44 + 35_280 * 6..44 + 3 * 35_280 * 6].as_chunks::<6>();
        for (frame, (actual, expected)) in excerpt_frames.iter().zip(full_frames).enumerate() {
            assert_eq!(actual, expected, "excerpt frame {frame}");
        }
        for end in [0, 10, project.0.len() - 1] {
            assert!(
                Project(project.0[..end].to_vec())
                    .open(OutputMode::Headless)
                    .is_err()
            );
        }
        Ok(())
    }
}
