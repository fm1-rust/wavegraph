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
const VERSION: u16 = 2;
const SLOTS: usize = crate::patterns::NAMES.len();
const LIMIT: usize = 8 * 1024 * 1024;

pub(crate) struct Project(pub Vec<u8>);
pub(crate) struct Opened {
    pub session: Session,
    pub editor: Editor,
    pub panel: Panel,
}

impl Panel {
    pub(crate) fn project(&self, editor: &Editor) -> io::Result<Project> {
        if !editor.can_save_arrangement() {
            return Err(io::Error::other(
                "Finish recording before saving or exporting",
            ));
        }
        let mut out = Writer::default();
        out.0.extend(MAGIC);
        out.word(VERSION);
        out.word(editor.tempo());
        let (first, last) = self.sync.loop_bars.bounds(0);
        out.byte(first);
        out.byte(last);
        out.flag(self.sync.loop_enabled);
        out.flag(self.sync.source == Source::Song);
        let scene = self.current_scene(editor);
        out.0.extend(scene.slots());
        for enabled in scene.enabled() {
            out.flag(enabled);
        }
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
                out.byte(state.loop_steps);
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
        for k in &self.tracks[2].knobs {
            out.byte(k.midi_value());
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
        for row in self.drum_gains {
            out.0.extend(row);
        }
        self.devices.write_project(&mut out);
        automation::write(&mut out, &editor.take_events(), self.voice_nodes())?;
        Ok(Project(out.0))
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
                edits.push(SlotSnapshot {
                    original: r.byte()?,
                    steps,
                    slide,
                    loop_steps: r.byte()?,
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

/// Two queued blocks, a pending send, and the next fresh block publish all preceding edits.
pub(super) fn drain(session: &mut Session) -> io::Result<()> {
    for _ in 0..4 {
        session.render_block()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use wavegraph::{Host, Note};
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
        assert_eq!(&excerpt[44..], &audio[44 + 35_280 * 6..44 + 3 * 35_280 * 6]);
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
