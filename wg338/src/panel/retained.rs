//! Inputs to artwork that can outlive a frame. Inspect the visible pattern
//! only on an edit or bank transition. Audio peak updates never scan its notes.
use super::{
    Bounds, Editor, Panel, STEPS,
    number::{self, Digits, Target},
};
use wavegraph::{Playback, Step};
use wavegraph_ui::layout::PanelTransform;

#[derive(PartialEq, Eq)]
pub(crate) struct PerformanceState {
    playing: bool,
    selection: super::Selection,
    note: Option<wavegraph::Note>,
    slide: bool,
    scenes: [bool; 4],
    store: bool,
    file: (String, Option<super::FileAction>, bool),
    confirm_project: bool,
    lanes: [bool; 4],
    fm1_connected: bool,
    transfer: Option<crate::sync::Direction>,
    status: String,
    take: (bool, bool, u8, u8),
    song: Option<super::song::SongPage>,
    edit_bar: Option<(u8, [Option<u8>; 4])>,
    loop_enabled: bool,
    locators: [(u16, Option<Digits>); 2],
}

#[derive(PartialEq, Eq)]
pub(crate) struct FaceState {
    steps: [Step; STEPS],
    slides: [bool; STEPS],
    bars: usize,
    bar: usize,
    slot: u8,
    sounding: u8,
    copy_from: Option<u8>,
    original: Option<u8>,
    undo_copy: bool,
    queued: Option<u8>,
    playing: bool,
    bass_cursor: Option<(usize, u8)>,
    drum_cursor: Option<(usize, usize)>,
    square: bool,
    muffler: u8,
    preset: Option<wavegraph_303::FactoryPreset>,
    loop_steps: u16,
    fx_open: bool,
}

/// The 303 has the largest bank of faceplate knobs (six synth parameters and drive).
const MAX_KNOBS: usize = 7;

#[derive(Clone, Copy, Default, PartialEq)]
struct TrackValues {
    positions: [f32; MAX_KNOBS],
    length: (u16, Option<Digits>),
    shuffle: bool,
    gains: [u8; 6],
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct ControlValues {
    pub(super) tempo: (u16, Option<Digits>),
    pub(super) shuffle_amount: (u16, Option<Digits>),
    pub(super) step: u64,
    pub(super) song_bars: Option<u8>,
    pub(super) playing: bool,
    tracks: [TrackValues; 4],
}

#[derive(Clone, Copy)]
pub(crate) enum Control {
    Tempo,
    ShuffleAmount,
    TrackShuffle(usize),
    Position,
    Dial(usize, usize),
    Length(usize),
    DrumGain(usize, usize),
}

impl ControlValues {
    pub(super) fn track_shuffle(&self, t: usize) -> bool {
        self.tracks[t].shuffle
    }

    pub(super) fn length(&self, t: usize) -> (u16, Option<Digits>) {
        self.tracks[t].length
    }
    pub(super) fn position(&self, t: usize, i: usize) -> f32 {
        self.tracks[t].positions[i]
    }
}

impl Control {
    pub(crate) fn track(self) -> Option<usize> {
        match self {
            Self::Dial(t, _) | Self::DrumGain(t, _) | Self::Length(t) | Self::TrackShuffle(t) => {
                Some(t)
            }
            _ => None,
        }
    }

    pub(crate) fn changed(self, old: &ControlValues, new: &ControlValues) -> bool {
        match self {
            Self::Tempo => old.tempo != new.tempo,
            Self::ShuffleAmount => old.shuffle_amount != new.shuffle_amount,
            Self::TrackShuffle(t) => old.track_shuffle(t) != new.track_shuffle(t),
            Self::Position => {
                (old.step, old.playing, old.song_bars) != (new.step, new.playing, new.song_bars)
            }
            Self::Dial(t, i) => old.position(t, i) != new.position(t, i),
            Self::Length(t) => old.length(t) != new.length(t),
            Self::DrumGain(t, i) => old.tracks[t].gains[i] != new.tracks[t].gains[i],
        }
    }
}

impl Panel {
    pub(crate) fn performance_state(&self, editor: &Editor) -> PerformanceState {
        let at = self.selected;
        let scene = self.current_scene(editor);
        PerformanceState {
            playing: self.playing,
            selection: at,
            note: self.note(editor, at),
            slide: self.pattern(editor, at.track).slide[at.step],
            scenes: self.sync.bank.song.scenes.map(|s| s == scene),
            store: self.destination == Some(super::banks::Destination::Scene),
            confirm_project: self.confirm_project(),
            file: {
                let (s, a, b) = self.file_revision();
                (s.to_owned(), a, b)
            },
            lanes: self.sync.enabled,
            fm1_connected: self.sync.connected,
            transfer: self.sync.direction,
            status: self.sync.status.clone(),
            take: self.take_display(editor),
            song: self.song_page(editor),
            edit_bar: self.bar_edits(editor),
            loop_enabled: self.sync.loop_enabled,
            locators: [Target::LoopStart, Target::LoopEnd].map(|t| self.number_state(t, editor)),
        }
    }

    pub(super) fn take_bars(&self, editor: &Editor) -> u8 {
        editor
            .arrangement()
            .map_or(self.sync.bank.song.take.bars, |s| s.take.bars)
    }

    pub(super) fn take_display(&self, editor: &Editor) -> (bool, bool, u8, u8) {
        let bars = self.take_bars(editor);
        let Some(p) = self.sync.performance else {
            return (false, false, 0, bars);
        };
        let pos = if p.progress.recording || p.progress.playing_take {
            p.progress.take_bar.saturating_add(1)
        } else {
            0
        };
        (p.recording, p.locked, pos, bars)
    }

    pub(crate) fn device_revisions(&self) -> [u64; 13] {
        self.devices.revision
    }

    pub(super) fn number_state(&self, target: Target, editor: &Editor) -> (u16, Option<Digits>) {
        (
            self.numeric_value(target, editor),
            self.number_edit
                .filter(|e| e.target == target)
                .map(|e| e.digits),
        )
    }

    pub(crate) fn face_state(&self, editor: &Editor, t: usize) -> FaceState {
        let bar = self.view_bar(t);
        let first = bar * STEPS;
        let pattern = self.pattern(editor, t);
        FaceState {
            steps: core::array::from_fn(|i| pattern.steps[first + i].clone()),
            slides: core::array::from_fn(|i| pattern.slide[first + i]),
            bars: pattern.steps.len() / STEPS,
            bar,
            slot: self.visible_slot(t),
            original: editor.slot_original(pattern.node, self.sounding_slot(t)),
            sounding: self.sounding_slot(t),
            copy_from: match self.destination {
                Some(super::banks::Destination::Pattern { track, source }) if track == t => {
                    Some(source)
                }
                _ => None,
            },
            undo_copy: self
                .undo_copy
                .as_ref()
                .is_some_and(|(track, _, _)| *track == t),
            queued: editor.selected_slot(pattern.node),
            playing: self.playing,
            bass_cursor: (t < 2).then(|| (self.bass_step_index(t), self.bass_octave(t))),
            drum_cursor: (t >= 2 && self.selected.track == t)
                .then_some((self.selected.step, self.selected.lane)),
            square: self.tracks[t].square,
            muffler: self.tracks[t].muffler,
            preset: self.bass.get(t).and_then(|b| b.preset),
            loop_steps: self.numeric_value(self.length_target(t), editor),
            fx_open: self.layout.fx_open(t),
        }
    }

    pub(crate) fn control_values(&self, editor: &Editor, playback: &Playback) -> ControlValues {
        let mut step = playback.step.or(playback.paused_step).unwrap_or(0);
        let song_bars = (self.sync.source == super::song::Source::Song).then(|| {
            let state = playback
                .arrangement
                .as_ref()
                .filter(|p| Some(p.generation) == editor.arrangement_generation());
            let bars = state
                .and_then(|p| p.progress.take())
                .map_or(self.sync.bank.song.take.bars, |take| take.bars);
            if let Some(p) = state
                && (p.progress.playing_take || p.progress.recording)
            {
                step = u64::from(p.progress.take_bar) * STEPS as u64 + step % STEPS as u64;
            } else if playback.step.is_none()
                && playback.paused_step.is_none()
                && self.sync.loop_enabled
            {
                step = u64::from(self.sync.loop_bars.bounds(bars).0 - 1) * STEPS as u64;
            }
            bars
        });
        ControlValues {
            tempo: self.number_state(Target::Tempo, editor),
            shuffle_amount: self.number_state(Target::Shuffle, editor),
            step,
            song_bars,
            playing: playback.step.is_some(),
            tracks: core::array::from_fn(|t| {
                let mut positions = [0.0; MAX_KNOBS];
                for (i, knob) in self.track_knobs(t).enumerate() {
                    positions[i] = knob.position;
                }
                TrackValues {
                    positions,
                    length: self.number_state(self.length_target(t), editor),
                    shuffle: editor
                        .track_shuffle(self.tracks[t].binding.id)
                        .unwrap_or(false),
                    gains: if t >= 2 {
                        self.drum_gains[t - 2]
                    } else {
                        [0; 6]
                    },
                }
            }),
        }
    }

    pub(crate) fn controls(&self) -> impl Iterator<Item = Control> {
        use Control::*;
        [Tempo, ShuffleAmount, Position]
            .into_iter()
            .chain((0..4).flat_map(|t| {
                let lanes = if t >= 2 && !self.artwork.collapsed(t) {
                    self.drum_gains[t - 2].len()
                } else {
                    0
                };
                self.track_knobs(t)
                    .enumerate()
                    .map(move |(i, _)| Dial(t, i))
                    .chain([Length(t), TrackShuffle(t)])
                    .chain((0..lanes).map(move |i| DrumGain(t, i)))
            }))
    }

    /// Enclose the full travel of the pointer, including its antialiased edge.
    pub(crate) fn control_area(&self, control: Control) -> (Option<PanelTransform>, Bounds) {
        use Control::*;
        let b = match control {
            Tempo => number::TEMPO,
            ShuffleAmount => number::SHUFFLE,
            TrackShuffle(t) => self.artwork.shuffle_lamp(t),
            Position => super::POSITION,
            Dial(t, i) => {
                let (x, y) = self.artwork.knob_center(t, i);
                Bounds::new(x - 17., y - 17., 34., 34.)
            }
            Length(t) => self.artwork.bank_length(t),
            DrumGain(t, i) => {
                let b = self.artwork.drum_gain(t, i);
                Bounds::new(b.x - 3., b.y + b.height * 0.5 - 6., b.width + 6., 12.)
            }
        };
        (control.track().map(|t| self.layout.face_fit(t)), b)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use wavegraph::{Host, OutputMode, RACK_3389};
    use winit::keyboard::{KeyCode, ModifiersState};

    #[test]
    fn shuffle_keys_follow_their_faceplates_and_only_repaint_the_edited_control()
    -> Result<(), Box<dyn core::error::Error>> {
        let (host, mut editor) = Host::start_with_track_banks(
            RACK_3389,
            122,
            OutputMode::Headless,
            crate::patterns::banks(),
        )?;
        let mut panel = Panel::new(&editor)?;
        let playback = Playback::default();
        let straight = panel.control_values(&editor, &playback);

        // Enter the triplet endpoint using the same field as the +/- controls.
        let b = number::SHUFFLE;
        assert!(panel.number_cursor(b.x + 32., b.y + 10.));
        assert!(panel.press(b.x + 32., b.y + 10., false, &mut editor));
        for key in [
            KeyCode::Digit1,
            KeyCode::Digit0,
            KeyCode::Digit0,
            KeyCode::Enter,
        ] {
            assert!(panel.key(key, ModifiersState::empty(), &mut editor));
        }
        let full = panel.control_values(&editor, &playback);
        assert_eq!(full.shuffle_amount, (100, None));
        assert!(Control::ShuffleAmount.changed(&straight, &full));
        assert!(!Control::Tempo.changed(&straight, &full));
        assert!(panel.press(b.x + 5., b.y + b.height - 3., true, &mut editor));
        assert_eq!(editor.shuffle_amount(), 90);

        for (folded, width, height) in [(false, 1378., 876.), (true, 1520., 960.)] {
            panel.set_shell_size(width, height);
            for track in 0..4 {
                if folded {
                    panel.toggle_fold(track);
                }
                let before = panel.control_values(&editor, &playback);
                let face = panel.face_state(&editor, track);
                let key = panel.artwork.shuffle_key(track);
                let (fit, lamp) = panel.control_area(Control::TrackShuffle(track));
                assert!(key.contains(lamp.x, lamp.y));
                let (x, y) = fit.expect("instrument face").to_surface(
                    f64::from(key.x + key.width * 0.5),
                    f64::from(key.y + key.height * 0.5),
                );
                assert!(panel.press(x as f32, y as f32, false, &mut editor));
                panel.release();
                let after = panel.control_values(&editor, &playback);
                assert_eq!(
                    editor.track_shuffle(panel.tracks[track].binding.id),
                    Some(!folded)
                );
                assert!(panel.face_state(&editor, track) == face);
                assert!(!Control::ShuffleAmount.changed(&before, &after));
                for t in 0..4 {
                    assert_eq!(
                        Control::TrackShuffle(t).changed(&before, &after),
                        t == track
                    );
                }
            }
        }
        host.shutdown()?;
        Ok(())
    }

    #[test]
    fn edits_invalidate_only_the_artwork_that_displays_the_value()
    -> Result<(), Box<dyn core::error::Error>> {
        let (host, mut editor) = Host::start_with_track_banks(
            RACK_3389,
            122,
            OutputMode::Headless,
            crate::patterns::banks(),
        )?;
        let mut panel = Panel::new(&editor)?;
        let faces =
            |p: &Panel, e: &Editor| -> [_; 4] { core::array::from_fn(|t| p.face_state(e, t)) };
        let before = faces(&panel, &editor);
        let playback = Playback::default();
        let controls = panel.control_values(&editor, &playback);
        assert!(panel.press(
            number::TEMPO.x + 6.,
            number::TEMPO.y + 6.,
            false,
            &mut editor
        ));
        assert!(faces(&panel, &editor) == before);
        let tempo = panel.control_values(&editor, &playback);
        assert!(Control::Tempo.changed(&controls, &tempo));
        assert!(!Control::Position.changed(&controls, &tempo));
        let (x, y) = panel.layout().knob_center(0, 1);
        panel.press(x, y, false, &mut editor);
        panel.drag(x, y - 12., false, &mut editor);
        panel.release();
        panel.wait_for_controls(&editor, |p| {
            p.tracks[0].knobs[1].position != tempo.position(0, 1)
        });
        let cutoff = panel.control_values(&editor, &playback);
        assert!(Control::Dial(0, 1).changed(&tempo, &cutoff));
        assert!(!Control::Dial(1, 1).changed(&tempo, &cutoff));
        assert!(faces(&panel, &editor) == before);
        let mut meters = playback;
        meters.peaks = [0.4, 0.8];
        meters.mixer_peaks = [0.1; 4];
        assert!(panel.control_values(&editor, &meters) == cutoff);

        panel.key(KeyCode::Enter, ModifiersState::empty(), &mut editor);
        let edited = faces(&panel, &editor);
        assert!(edited[0] != before[0]);
        assert!(edited[1..] == before[1..]);

        // Moving drum-grid focus must also erase the previous selection.
        for track in [2, 3] {
            let cell = panel.layout().cell(track, 0, 0);
            panel.press(cell.x + 2., cell.y + 2., false, &mut editor);
            panel.release();
            if track == 2 {
                assert!(panel.face_state(&editor, 2) != edited[2]);
            }
        }
        let drum_selection = faces(&panel, &editor);
        panel.key(KeyCode::Tab, ModifiersState::SHIFT, &mut editor);
        let moved = faces(&panel, &editor);
        assert!(moved[..2] == drum_selection[..2]);
        assert!(moved[2] != drum_selection[2] && moved[3] != drum_selection[3]);
        host.shutdown()?;
        Ok(())
    }
}
