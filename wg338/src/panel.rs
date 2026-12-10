//! WG-338 rack controls in logical panel coordinates.
#![allow(
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    reason = "Each rack row shows sixteen steps at a time. Layout indices and integral logical pixels fit exactly in f32; MIDI values and pointer-derived indices are range checked before narrowing."
)]
mod banks;
mod bass;
mod devices;
mod draw;
mod layout;
mod presentation;
mod presets;
pub(crate) use presets::{PresetMenu, PresetPicker};
mod retained;
mod sync_controls;

use bass::{BassAction, BassEdit, is_black};
#[cfg(test)]
pub(crate) use layout::COMPACT_HEIGHT;
use layout::{DividerDrag, RackSizing};
pub(crate) use layout::{FULL_RACK_HEIGHT, RackLayout};
pub(crate) use presentation::RackView;
pub(crate) use retained::{ChromeState, Control, ControlValues, FaceState};

use crate::patterns::TRACKS;
use wavegraph::{Editor, InstrumentId, MidiCommand, Note, Pattern, TrackBinding};
use wavegraph_303::{
    Performance, Program, Tb303,
    ui::{dial, rack},
};
use wavegraph_808::{Tr808, Voice as Drum808};
use wavegraph_909::{Tr909, Voice as Drum909};
use wavegraph_ui::{ColorScheme, Colorable};
use winit::keyboard::{KeyCode, ModifiersState};

pub(crate) const WIDTH: f32 = 1264.0;
pub(crate) const HEIGHT: f32 = 806.0;
const GRID_X: f32 = 376.0;
const STEPS: usize = 16;

pub(crate) trait Canvas {
    fn painter(
        &mut self,
    ) -> impl wavegraph_ui::PathPainter<Color = u32, Error = core::convert::Infallible>;
    /// Compose a faceplate's uniform fit with the rack transform, or return to rack coordinates.
    fn set_face(&mut self, fit: Option<wavegraph_ui::layout::PanelTransform>);
    /// Place the two-line WaveGraph WG-338 title at its top-left corner.
    fn rack_title(&mut self, x: f32, y: f32);
    /// Colors are opaque 0xRRGGBB. Text is positioned by its top-left corner.
    fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: u32);
    fn line(&mut self, x: f32, y: f32, x2: f32, y2: f32, width: f32, color: u32);
    fn text(&mut self, x: f32, y: f32, size: f32, s: &str, color: u32);
    fn centered_text(&mut self, center_x: f32, y: f32, size: f32, s: &str, color: u32);
    fn circle(&mut self, x: f32, y: f32, r: f32, color: u32);
    fn rounded_rect(&mut self, bounds: Bounds, radius: f32, color: u32);
    fn rounded_gradient(&mut self, bounds: Bounds, radius: f32, colors: [u32; 3]);
    fn triangle(&mut self, a: (f32, f32), b: (f32, f32), c: (f32, f32), color: u32);
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Bounds {
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) width: f32,
    pub(crate) height: f32,
}

impl Bounds {
    pub(crate) const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }
    fn contains(self, x: f32, y: f32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.width && y < self.y + self.height
    }
}

const PLAY: Bounds = Bounds::new(392., 9., 121., 53.);
const SLOWER: Bounds = Bounds::new(307., 23., 29., 25.);
const FASTER: Bounds = Bounds::new(341., 23., 29., 25.);
const FOOT_Y: f32 = 701.0;
const MINUS: Bounds = Bounds::new(370.0, FOOT_Y, 34.0, 27.0);
const PLUS: Bounds = Bounds::new(409.0, FOOT_Y, 34.0, 27.0);
const HIT: Bounds = Bounds::new(453.0, FOOT_Y, 74.0, 27.0);
const ACCENT: Bounds = Bounds::new(535.0, FOOT_Y, 80.0, 27.0);
const SLIDE: Bounds = Bounds::new(623.0, FOOT_Y, 70.0, 27.0);

const TITLES: [&str; 4] = ["TB-303 A", "TB-303 B", "TR-808", "TR-909"];
pub(crate) const INSTRUMENT_COLORS: [ColorScheme; 4] = [
    Tb303::COLOR_SCHEME,
    Tb303::COLOR_SCHEME,
    Tr808::COLOR_SCHEME,
    Tr909::COLOR_SCHEME,
];
const DRUM808: &[(u8, &str)] = &[
    (Drum808::Kick.midi_note(), "KICK"),
    (Drum808::Snare.midi_note(), "SNARE"),
    (Drum808::ClosedHat.midi_note(), "CH"),
    (Drum808::OpenHat.midi_note(), "OH"),
    (Drum808::Clap.midi_note(), "CLAP"),
    (Drum808::Cowbell.midi_note(), "COWBELL"),
];
const DRUM909: &[(u8, &str)] = &[
    (Drum909::Kick.midi_note(), "KICK"),
    (Drum909::Snare.midi_note(), "SNARE"),
    (Drum909::Clap.midi_note(), "CLAP"),
    (Drum909::ClosedHat.midi_note(), "CH"),
    (Drum909::OpenHat.midi_note(), "OH"),
    (Drum909::Ride.midi_note(), "RIDE"),
];

fn lanes(track: usize) -> &'static [(u8, &'static str)] {
    match track {
        2 => DRUM808,
        3 => DRUM909,
        _ => &[],
    }
}

fn lane_pitch(track: usize, note: u8) -> u8 {
    if track == 3 {
        Drum909::from_midi_note(note).map_or(note, Drum909::midi_note)
    } else {
        note
    }
}

#[derive(Clone, Copy)]
struct Knob {
    name: &'static str,
    cc: u8,
    /// Position on the drawn dial, including edits between MIDI steps.
    position: f32,
}

impl Knob {
    fn from_midi(name: &'static str, cc: u8, value: u8) -> Self {
        Self {
            name,
            cc,
            position: f32::from(value),
        }
    }

    fn midi_value(self) -> u8 {
        self.position.round() as u8
    }
}

fn midi(unit: f32) -> u8 {
    (127. * unit.clamp(0., 1.)).round() as u8
}

struct Track {
    binding: TrackBinding,
    /// Index into the editor's collection of sequenced instruments.
    pattern: usize,
    knobs: Vec<Knob>,
    square: bool,
    muffler: u8,
}

impl Track {
    fn show_bass(&mut self, program: Program) {
        self.square = program.waveform == wavegraph_303::Waveform::Square;
        self.muffler = program.muffler as u8;
        self.knobs.clear();
        self.knobs.extend(rack::DIALS.map(|(name, parameter)| {
            Knob {
                name,
                cc: parameter.cc(),
                position: dial::position(program.message(parameter))
                    .unwrap_or_else(|| f32::from(program.midi_value(parameter))),
            }
        }));
    }
}

#[derive(Clone, Copy, Default)]
struct Selection {
    track: usize,
    lane: usize,
    step: usize,
}

#[derive(Clone, Copy)]
enum PaintMode {
    Write(Note),
    Clear,
    Accent(bool),
    Slide(bool),
}

#[derive(Clone, Copy)]
enum Drag {
    BassDial {
        row: usize,
        drag: dial::Drag<InstrumentId<&'static str>>,
    },
    Divider(DividerDrag),
    Grid(Selection, PaintMode),
    BassStep(usize, Option<bool>),
    Pitch(usize),
    Knob {
        track: usize,
        knob: usize,
        y: f32,
        value: f32,
        sent: u8,
    },
    Volume(usize),
    DrumGain {
        track: usize,
        lane: usize,
    },
    Fader(devices::Group, Bounds, i16),
    Device {
        group: devices::Group,
        index: usize,
        y: f32,
        value: f32,
        range: i16,
        min: i16,
    },
}

pub(crate) struct Panel {
    page: RackLayout,
    layout: RackLayout,
    artwork: RackLayout,
    sizing: RackSizing,
    view: RackView,
    window_size: (f32, f32),
    sync: sync_controls::SyncControls,
    devices: devices::Devices,
    tracks: [Track; 4],
    drum_gains: [[u8; 6]; 2],
    banks: [banks::BankView; 4],
    pattern_keys: bool,
    selected: Selection,
    bass: [BassEdit; 2],
    pub(crate) preset_picker: PresetPicker,
    playing: bool,
    drag: Option<Drag>,
    error: Option<String>,
}

impl Panel {
    pub(crate) fn new(editor: &Editor) -> Result<Self, String> {
        let playback = editor.playback();
        let track = |t: usize| -> Result<Track, String> {
            let id = TRACKS[t];
            let binding = editor
                .track_binding(id)
                .ok_or_else(|| format!("missing WG-338 track {}", id.number()))?;
            let alias = editor
                .node_alias(binding.voice)
                .expect("resolved instrument");
            let index = editor
                .patterns()
                .iter()
                .position(|p| {
                    p.node == binding.voice
                        && p.kind == ["tb303", "tb303", "tr808", "tr909"][t]
                        && !p.steps.is_empty()
                        && p.steps.len().is_multiple_of(STEPS)
                })
                .ok_or_else(|| format!("WG-338 requires a {alias} pattern in complete bars"))?;
            let option = |name, default: f32| {
                editor
                    .option(alias, name)
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(default)
            };
            let knob = Knob::from_midi;
            let knobs = match t {
                0 | 1 => Vec::with_capacity(rack::DIALS.len()),
                2 => vec![
                    knob("BD tone", 74, option("kick_tone", 78.) as u8),
                    knob("Decay", 75, option("kick_decay", 57.) as u8),
                    knob("SD tone", 71, option("snare_tone", 58.) as u8),
                    knob("Snappy", 16, option("snappy", 91.) as u8),
                ],
                _ => vec![knob("Decay", 75, midi(option("decay", 55.) / 100.))],
            };
            Ok(Track {
                binding,
                pattern: index,
                knobs,
                square: false,
                muffler: 0,
            })
        };
        let mut tracks = [track(0)?, track(1)?, track(2)?, track(3)?];
        let bass = core::array::from_fn(|track| {
            let pattern = &editor.patterns()[tracks[track].pattern];
            let performance = playback
                .bass_performance(pattern.node)
                .expect("bound 303 performance");
            tracks[track].show_bass(performance.effective_program());
            let initial = pattern.steps.iter().find_map(|s| s.first());
            BassEdit::new(initial.map_or(48, |n| n.number), pattern.node, performance)
        });
        let layout = RackLayout::for_view(RackView::FULL, RackSizing::default());
        let devices = devices::Devices::new(editor, layout, tracks.each_ref().map(|t| t.binding));
        Ok(Self {
            page: layout,
            layout,
            artwork: layout.authored(),
            sizing: RackSizing::default(),
            view: RackView::FULL,
            window_size: (WIDTH, FULL_RACK_HEIGHT),
            tracks,
            drum_gains: [[64; 6]; 2],
            banks: Default::default(),
            pattern_keys: false,
            selected: Selection::default(),
            bass,
            preset_picker: PresetPicker::Idle,
            playing: false,
            drag: None,
            error: None,
            sync: Default::default(),
            devices,
        })
    }

    /// State represented by the last frame, for waking the idle window on a control edit.
    pub(crate) fn observed_bass(&self) -> [(u8, Performance); 2] {
        self.bass.each_ref().map(|b| (b.node, b.performance))
    }

    fn sync_bass_controls(&mut self, playback: &wavegraph::Playback) -> bool {
        let mut face_changed = false;
        for (t, bass) in self.bass.iter_mut().enumerate() {
            let Some(performance) = playback.bass_performance(bass.node) else {
                continue;
            };
            if bass.performance != performance {
                bass.performance = performance;
                let track = &mut self.tracks[t];
                let switches = (track.square, track.muffler);
                track.show_bass(performance.effective_program());
                face_changed |= switches != (track.square, track.muffler);
            }
        }
        face_changed
    }

    pub(crate) fn layout(&self) -> RackLayout {
        self.layout
    }

    pub(crate) fn artwork(&self) -> RackLayout {
        self.artwork
    }

    pub(crate) fn shell_contains(&self, x: f32, y: f32) -> bool {
        self.layout.window_bounds().contains(x, y)
    }

    pub(crate) fn echo_interval(&self, bpm: u16) -> core::time::Duration {
        self.devices.echo_interval(bpm)
    }

    fn track_knobs(&self, track: usize) -> impl Iterator<Item = Knob> + '_ {
        self.tracks[track].knobs.iter().copied().chain(
            (track == 3)
                .then(|| self.devices.sends(track))
                .into_iter()
                .flatten(),
        )
    }

    pub(crate) fn manual_folds(&self) -> [bool; 4] {
        self.sizing.folded
    }

    pub(crate) fn set_window(&mut self, view: RackView, width: f32, height: f32) {
        if self.view != view || self.window_size != (width, height) {
            self.cancel();
            self.window_size = (width, height);
            if self.view != view {
                self.view = view;
                self.place_rows();
            } else {
                self.layout = self.page.in_window(self.window_size);
            }
            self.devices.refresh_layout(self.layout);
        }
    }

    #[cfg(test)]
    pub(crate) fn set_view(&mut self, view: RackView) {
        self.set_window(view, WIDTH, view.height());
    }

    #[cfg(test)]
    pub(crate) fn set_shell_size(&mut self, width: f32, height: f32) {
        self.set_window(self.view, width, height);
    }

    fn place_rows(&mut self) {
        self.page = RackLayout::for_view(self.view, self.sizing);
        self.artwork = self.page.authored();
        self.layout = self.page.in_window(self.window_size);
    }

    fn toggle_fold(&mut self, track: usize) {
        self.sizing.toggle_fold(track);
        // A compact frame stays valid until the viewport reconsiders its grants.
        if !self.view.is_compact() {
            self.place_rows();
        }
    }

    pub(crate) fn resize_cursor(&self, x: f32, y: f32) -> bool {
        self.sync.direction != Some(crate::sync::Direction::Receive)
            && self.preset_picker.menu().is_none()
            && (self.dragging_divider()
                || (self.drag.is_none() && self.layout.divider_at(x, y).is_some()))
    }

    pub(crate) fn dragging_divider(&self) -> bool {
        matches!(self.drag, Some(Drag::Divider(_)))
    }

    pub(crate) fn is_playing(&self) -> bool {
        self.playing
    }

    fn pattern<'a>(&self, editor: &'a Editor, track: usize) -> &'a Pattern {
        let pattern = &editor.patterns()[self.tracks[track].pattern];
        editor
            .slot_pattern(pattern.node, self.visible_slot(track))
            .unwrap_or(pattern)
    }

    fn note(&self, editor: &Editor, at: Selection) -> Option<Note> {
        let step = &self.pattern(editor, at.track).steps[at.step];
        if at.track < 2 {
            step.first().copied()
        } else {
            step.iter()
                .find(|n| lane_pitch(at.track, n.number) == lanes(at.track)[at.lane].0)
                .copied()
        }
    }

    fn write(&mut self, editor: &mut Editor, at: Selection, mode: PaintMode) {
        self.selected = at;
        if at.track < 2 {
            self.bass[at.track].step = at.step;
        }
        let pattern = self.pattern(editor, at.track);
        let replacement = match mode {
            PaintMode::Slide(enabled) => {
                if pattern.slide[at.step] != enabled {
                    self.error = editor
                        .set_slot_slide(pattern.node, self.visible_slot(at.track), at.step, enabled)
                        .err()
                        .map(|e| e.to_string());
                }
                return;
            }
            PaintMode::Accent(enabled) => {
                let mut note = self.new_note(editor, at);
                if !enabled && self.note(editor, at).is_none() {
                    return;
                }
                note.velocity = if enabled { 116 } else { 88 };
                Some(note)
            }
            PaintMode::Write(note) => Some(note),
            PaintMode::Clear => None,
        };
        let mut notes = pattern.steps[at.step].clone();
        if at.track < 2 {
            notes.clear();
        } else {
            notes.retain(|n| lane_pitch(at.track, n.number) != lanes(at.track)[at.lane].0);
        }
        if let Some(note) = replacement {
            // Each displayed lane has one unique note in the factory drum maps.
            if notes.push(note).is_err() {
                return;
            }
        }
        if notes != pattern.steps[at.step] {
            self.error = editor
                .set_slot_step(pattern.node, self.visible_slot(at.track), at.step, &notes)
                .err()
                .map(|e| e.to_string());
        }
    }

    fn new_note(&self, editor: &Editor, at: Selection) -> Note {
        self.note(editor, at).unwrap_or_else(|| Note {
            number: if at.track < 2 {
                self.bass[at.track].last_pitch
            } else {
                lanes(at.track)[at.lane].0
            },
            velocity: 88,
        })
    }

    fn transpose(&mut self, editor: &mut Editor, delta: i16) {
        let at = self.selected;
        if at.track < 2 {
            let mut note = self.new_note(editor, at);
            note.number = (i16::from(note.number) + delta).clamp(0, 127) as u8;
            self.write(editor, at, PaintMode::Write(note));
            if self.note(editor, at) == Some(note) {
                self.bass[at.track].show(note.number);
            }
        }
    }

    fn toggle(&mut self, editor: &mut Editor, accent: bool) {
        let at = self.selected;
        let note = self.new_note(editor, at);
        let mode = if accent && at.track != 3 {
            PaintMode::Accent(note.velocity < 100)
        } else if self.note(editor, at).is_some() {
            PaintMode::Clear
        } else {
            PaintMode::Write(note)
        };
        self.write(editor, at, mode);
    }

    fn slide(&mut self, editor: &mut Editor) {
        let at = self.selected;
        let pattern = self.pattern(editor, at.track);
        if at.track < 2 {
            self.write(editor, at, PaintMode::Slide(!pattern.slide[at.step]));
        }
    }

    fn cc(&mut self, editor: &Editor, track: usize, controller: u8, value: u8) -> bool {
        let result = editor.set_track_control(self.tracks[track].binding.id, controller, value);
        self.error = result.err().map(|e| e.to_string());
        self.error.is_none()
    }

    fn transport(&mut self, editor: &Editor, restart: bool) {
        let result = if restart {
            editor.control().send(MidiCommand::Play)
        } else {
            editor.toggle_transport()
        };
        self.error = result.err().map(|e| e.to_string());
    }

    fn volume(&mut self, editor: &Editor, t: usize, x: f32) {
        let box_ = self.artwork.fader(t);
        let value = (255. * ((x - box_.x) / box_.width).clamp(0., 1.)).round() as i16;
        self.error = self
            .devices
            .set_field(devices::Group::Level(t), 0, value, editor)
            .err()
            .map(|e| e.to_string());
    }

    fn set_drum_gain(&mut self, editor: &Editor, track: usize, lane: usize, x: f32) {
        let b = self.artwork.drum_gain(track, lane);
        let value = midi((x - b.x) / b.width);
        let cc = wavegraph::rack::DRUM_GAIN_CCS.start + lane as u8;
        if self.drum_gains[track - 2][lane] != value && self.cc(editor, track, cc, value) {
            self.drum_gains[track - 2][lane] = value;
        }
    }

    pub(crate) fn press(&mut self, x: f32, y: f32, shift: bool, editor: &mut Editor) -> bool {
        self.drag = None;
        if self.sync.direction == Some(crate::sync::Direction::Receive) {
            return false;
        }
        if let Some(menu) = self.preset_picker.menu() {
            return self.press_preset_menu(menu, x, y, editor);
        }
        let deselected = self.blur_preset_picker();
        self.press_rack(x, y, shift, editor) || deselected
    }

    fn press_rack(&mut self, x: f32, y: f32, shift: bool, editor: &mut Editor) -> bool {
        if let Some(pair) = self.layout.divider_at(x, y) {
            self.drag = Some(Drag::Divider(DividerDrag::new(
                self.layout,
                self.sizing,
                pair,
                y,
            )));
            return false;
        }
        if self.layout.master_fx().contains(x, y) {
            self.devices.show(devices::Page::Master, self.layout);
            return true;
        }
        if self.layout.pattern_keys_button().contains(x, y) {
            self.pattern_keys = !self.pattern_keys;
            return true;
        }
        if self.devices.open() && y >= self.layout.footer_top {
            match self.devices.press(x, y, shift, editor, self.layout) {
                Ok((dirty, drag)) => {
                    self.error = None;
                    self.drag = drag;
                    return dirty;
                }
                Err(e) => {
                    self.error = Some(e.to_string());
                    return false;
                }
            }
        }
        if self.sync_press(x, y, shift, editor) {
            return true;
        }
        if PLAY.contains(x, y) {
            self.transport(editor, shift);
            return false;
        }
        let slower = SLOWER.contains(x, y);
        if slower || FASTER.contains(x, y) {
            let increment = if shift { 10 } else { 1 };
            let bpm = if slower {
                editor.tempo().saturating_sub(increment)
            } else {
                editor.tempo().saturating_add(increment)
            };
            self.error = editor
                .set_tempo(bpm.clamp(30, 300))
                .err()
                .map(|e| e.to_string());
            return false; // The tempo readout has its own retained pixels.
        }
        let at = self.selected;
        if at.track < 2
            && (self.layout.footer_bounds(MINUS).contains(x, y)
                || self.layout.footer_bounds(PLUS).contains(x, y))
        {
            let delta = if shift { 12 } else { 1 };
            self.transpose(
                editor,
                if self.layout.footer_bounds(MINUS).contains(x, y) {
                    -delta
                } else {
                    delta
                },
            );
            return true;
        }
        if at.track < 2 && self.layout.footer_bounds(SLIDE).contains(x, y) {
            self.slide(editor);
            return true;
        }
        if self.layout.footer_bounds(HIT).contains(x, y) {
            self.toggle(editor, false);
            return true;
        }
        if at.track != 3 && self.layout.footer_bounds(ACCENT).contains(x, y) {
            self.toggle(editor, true);
            return true;
        }
        let Some((t, (x, y))) = self.layout.face_at(x, y) else {
            return false;
        };
        self.press_face(t, x, y, shift, editor)
    }

    /// Coordinates below are local to the instrument's authored artwork.
    fn press_face(&mut self, t: usize, x: f32, y: f32, shift: bool, editor: &mut Editor) -> bool {
        if t < 2 && self.artwork.preset_button(t).contains(x, y) {
            self.open_preset_menu(t);
            return false;
        }
        if self.artwork.channel_fx(t).contains(x, y) {
            self.devices.show(devices::Page::Inserts(t), self.layout);
            return true;
        }
        if (!self.view.is_compact() || !self.artwork.collapsed(t))
            && self.artwork.fold_button(t).contains(x, y)
        {
            self.toggle_fold(t);
            return true;
        }
        if self.press_bank(t, x, y, editor) {
            return true;
        }
        let switch = self.artwork.waveform(t);
        if t < 2
            && !self.artwork.collapsed(t)
            && let Some(detent) = (0..3).find(|&d| self.artwork.muffler_switch(t, d).contains(x, y))
        {
            let mode = [
                wavegraph_303::Muffler::Off,
                wavegraph_303::Muffler::One,
                wavegraph_303::Muffler::Two,
            ][usize::from(detent)];
            self.error = editor
                .set_track_303_parameter(
                    self.tracks[t].binding.id,
                    wavegraph_303::Message::Muffler(mode),
                )
                .err()
                .map(|err| err.to_string());
            return true;
        }
        if !self.artwork.collapsed(t) && t < 2 && switch.contains(x, y) {
            let square = x >= switch.x + switch.width * 0.5;
            let waveform = if square {
                wavegraph_303::Waveform::Square
            } else {
                wavegraph_303::Waveform::Sawtooth
            };
            self.error = editor
                .set_track_303_parameter(
                    self.tracks[t].binding.id,
                    wavegraph_303::Message::Waveform(waveform),
                )
                .err()
                .map(|err| err.to_string());
            return true;
        }
        if self.artwork.fader(t).contains(x, y) {
            self.drag = Some(Drag::Volume(t));
            self.volume(editor, t, x);
            return false;
        }
        let knob_hit = self.track_knobs(t).enumerate().find(|&(index, _)| {
            if t < 2 {
                return self.artwork.bass_dial(t, index).contains(x, y);
            }
            let (cx, cy) = self.artwork.knob_center(t, index);
            Bounds::new(cx - 22., cy - 20., 44., 43.).contains(x, y)
        });
        if let Some((index, knob)) = knob_hit {
            if t < 2
                && let Some((drag, begin)) = dial::Drag::capture(
                    self.tracks[t].binding.instrument,
                    self.bass[t]
                        .performance
                        .effective(self.artwork.bass_dial(t, index).parameter),
                    y,
                )
            {
                self.dial_edit(editor, begin);
                self.drag = Some(Drag::BassDial { row: t, drag });
                return false;
            }
            self.drag = Some(Drag::Knob {
                track: t,
                knob: index,
                y,
                value: knob.position,
                sent: knob.midi_value(),
            });
            return false;
        }
        if self.artwork.collapsed(t) {
            return false;
        }
        if t < 2 {
            return self.press_bass(t, x, y, shift, editor);
        }
        if let Some(lane) =
            (0..lanes(t).len()).find(|&lane| self.artwork.drum_gain(t, lane).contains(x, y))
        {
            self.drag = Some(Drag::DrumGain { track: t, lane });
            self.set_drum_gain(editor, t, lane, x);
            return false;
        }
        if let Some(at) = self.artwork.grid_hit(t, self.view_bar(t), x, y) {
            let existing = self.note(editor, at);
            let note = self.new_note(editor, at);
            let mode = if shift && t != 3 {
                PaintMode::Accent(note.velocity < 100)
            } else if existing.is_some() {
                PaintMode::Clear
            } else {
                PaintMode::Write(note)
            };
            self.write(editor, at, mode);
            self.drag = Some(Drag::Grid(at, mode));
            return true;
        }
        false
    }

    pub(crate) fn drag(&mut self, x: f32, y: f32, shift: bool, editor: &mut Editor) -> bool {
        let (x, y) = match self.drag {
            Some(
                Drag::Pitch(t)
                | Drag::BassStep(t, _)
                | Drag::Volume(t)
                | Drag::DrumGain { track: t, .. }
                | Drag::BassDial { row: t, .. }
                | Drag::Knob { track: t, .. }
                | Drag::Grid(Selection { track: t, .. }, _),
            ) => self.layout.face_point(t, x, y),
            _ => (x, y),
        };
        match self.drag {
            Some(Drag::Divider(drag)) => {
                if drag.update(y, &mut self.sizing) {
                    self.place_rows();
                    return true;
                }
            }
            Some(Drag::Fader(group, b, max)) => {
                self.error = self
                    .devices
                    .fader(group, b, max, x, editor)
                    .err()
                    .map(|e| e.to_string())
            }
            Some(drag @ Drag::Device { .. }) => match self.devices.drag(drag, y, shift, editor) {
                Ok(next) => {
                    self.drag = Some(next);
                    self.error = None;
                }
                Err(e) => self.error = Some(e.to_string()),
            },
            Some(Drag::Pitch(t)) => return self.drag_pitch(t, x, y, editor),
            Some(Drag::BassStep(t, accent)) => return self.drag_bass_step(t, x, y, accent, editor),
            Some(Drag::Volume(t)) => self.volume(editor, t, x),
            Some(Drag::DrumGain { track, lane }) => self.set_drum_gain(editor, track, lane, x),
            Some(Drag::BassDial { row, mut drag }) => {
                if drag
                    .move_to(y, shift)
                    .is_none_or(|edit| self.dial_edit(editor, edit))
                {
                    self.drag = Some(Drag::BassDial { row, drag });
                }
            }
            Some(Drag::Knob {
                track,
                knob,
                y: previous,
                value,
                mut sent,
            }) => {
                let value =
                    (value + (previous - y) * if shift { 0.12 } else { 1. }).clamp(0., 127.);
                let next = value.round() as u8;
                let control = self.track_knobs(track).nth(knob).expect("held knob");
                if next != sent {
                    if knob >= self.tracks[track].knobs.len() {
                        self.error = self
                            .devices
                            .set_send(track, knob - self.tracks[track].knobs.len(), next, editor)
                            .err()
                            .map(|e| e.to_string());
                    } else if self.cc(editor, track, control.cc, next) && track >= 2 {
                        self.tracks[track].knobs[knob].position = f32::from(next);
                    }
                    // The pointer can reverse before the next block reaches the display.
                    // A full queue leaves this value eligible for retry on the next event.
                    if self.error.is_none() {
                        sent = next;
                    }
                }
                self.drag = Some(Drag::Knob {
                    track,
                    knob,
                    y,
                    value,
                    sent,
                });
            }
            Some(Drag::Grid(start, mode)) => {
                let Some(end) = self.artwork.grid_hit(start.track, start.step / STEPS, x, y) else {
                    return false;
                };
                if start.lane != end.lane || start.step == end.step {
                    return false;
                }
                // Fill skipped columns in either direction, including fast pointer strokes.
                let mut at = start;
                while at.step != end.step {
                    if end.step > at.step {
                        at.step += 1;
                    } else {
                        at.step -= 1;
                    }
                    self.write(editor, at, mode);
                }
                self.drag = Some(Drag::Grid(end, mode));
                return true;
            }
            None => (),
        }
        false
    }

    /// WG-338 applies each live change immediately. Opening or closing a gesture
    /// leaves the program and any playing automation alone.
    pub(crate) fn dial_edit(
        &mut self,
        editor: &Editor,
        edit: dial::Edit<InstrumentId<&str>>,
    ) -> bool {
        if let dial::Gesture::Change(message) = edit.gesture {
            self.error = editor
                .set_instrument_303_parameter(edit.target.entity, message)
                .err()
                .map(|error| error.to_string());
            return self.error.is_none();
        }
        true
    }

    pub(crate) fn release(&mut self) -> Option<dial::Edit<InstrumentId<&'static str>>> {
        match self.drag.take() {
            Some(Drag::BassDial { drag, .. }) => Some(drag.end()),
            _ => None,
        }
    }

    pub(crate) fn cancel(&mut self) -> Option<dial::Edit<InstrumentId<&'static str>>> {
        match self.drag.take() {
            Some(Drag::BassDial { drag, .. }) => Some(drag.cancel()),
            _ => None,
        }
    }

    pub(crate) fn key(
        &mut self,
        key: KeyCode,
        modifiers: ModifiersState,
        editor: &mut Editor,
    ) -> bool {
        if self.sync.direction == Some(crate::sync::Direction::Receive) {
            return false;
        }
        let command = if cfg!(target_os = "macos") {
            ModifiersState::SUPER
        } else {
            ModifiersState::CONTROL
        };
        if key == KeyCode::KeyG && modifiers == command && self.preset_picker.menu().is_none() {
            self.pattern_keys = !self.pattern_keys;
            return true;
        }
        if modifiers
            .intersects(ModifiersState::ALT | ModifiersState::CONTROL | ModifiersState::SUPER)
        {
            return false;
        }
        let shift = modifiers.shift_key();
        if self.pattern_keys
            && self.preset_picker.menu().is_none()
            && let Some((track, slot)) = banks::pattern_shortcut(key, shift)
        {
            self.blur_preset_picker();
            self.select_bank_slot(editor, track, slot);
            return true;
        }
        if let Some(dirty) = self.preset_key(key, editor) {
            return dirty;
        }
        let at = self.selected;
        match key {
            KeyCode::Space => self.transport(editor, shift),
            KeyCode::ArrowLeft | KeyCode::ArrowRight => {
                let delta = if key == KeyCode::ArrowRight {
                    1
                } else {
                    STEPS - 1
                };
                let step = self.view_bar(at.track) * STEPS + (at.step + delta) % STEPS;
                self.select_step(editor, at.track, step);
            }
            KeyCode::ArrowUp | KeyCode::ArrowDown if at.track < 2 => {
                let delta = if shift { 12 } else { 1 };
                self.transpose(
                    editor,
                    if key == KeyCode::ArrowUp {
                        delta
                    } else {
                        -delta
                    },
                );
            }
            KeyCode::ArrowUp => self.selected.lane = at.lane.saturating_sub(1),
            KeyCode::ArrowDown => self.selected.lane = (at.lane + 1).min(lanes(at.track).len() - 1),
            KeyCode::Tab => {
                let track = (at.track + if shift { 3 } else { 1 }) % 4;
                let step = if track < 2 {
                    self.bass[track].step
                } else {
                    self.view_bar(track) * STEPS + at.step % STEPS
                };
                self.selected = Selection {
                    track,
                    lane: 0,
                    step,
                };
            }
            KeyCode::Delete | KeyCode::Backspace => self.write(editor, at, PaintMode::Clear),
            KeyCode::Enter => self.toggle(editor, false),
            KeyCode::KeyS => self.slide(editor),
            KeyCode::KeyA if at.track != 3 => self.toggle(editor, true),
            _ => return false,
        }
        key != KeyCode::Space
    }
}

#[cfg(test)]
impl Panel {
    fn wait_for_controls(&mut self, editor: &Editor, ready: impl Fn(&Self) -> bool) {
        use core::time::Duration;
        use std::time::Instant;
        let start = Instant::now();
        loop {
            self.sync_bass_controls(&editor.playback());
            if ready(self) {
                return;
            }
            assert!(
                start.elapsed() < Duration::from_secs(3),
                "control edit was not submitted"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wavegraph::{Host, OutputMode, RACK_3389};
    use wavegraph_303::{Message as BassMessage, Parameter};

    #[test]
    fn a_fine_cutoff_drag_targets_the_captured_303_during_clip_automation()
    -> Result<(), Box<dyn core::error::Error>> {
        check_filter_drag(Parameter::Cutoff, Parameter::Resonance)
    }

    #[test]
    fn a_fine_resonance_drag_targets_the_captured_303_during_clip_automation()
    -> Result<(), Box<dyn core::error::Error>> {
        check_filter_drag(Parameter::Resonance, Parameter::Cutoff)
    }

    #[test]
    fn a_fine_env_mod_drag_leaves_decay_automated() -> Result<(), Box<dyn core::error::Error>> {
        check_filter_drag(Parameter::EnvMod, Parameter::Decay)
    }

    #[test]
    fn a_fine_decay_drag_leaves_env_mod_automated() -> Result<(), Box<dyn core::error::Error>> {
        check_filter_drag(Parameter::Decay, Parameter::EnvMod)
    }

    fn check_filter_drag(
        parameter: Parameter,
        other: Parameter,
    ) -> Result<(), Box<dyn core::error::Error>> {
        use wavegraph::{ClipEvent, MidiMessage};
        use wavegraph_core::parameter::ParameterOwner;
        let mut banks = crate::patterns::banks();
        banks[0].clips[0].events.clear();
        banks[1].clips[0].events = [parameter, other]
            .map(|p| ClipEvent {
                tick: 0,
                message: MidiMessage::Control(p.cc(), 64),
            })
            .to_vec();
        let source = RACK_3389
            .replace("ch=2 ", "ch=1 ")
            .replace("harmony", "high");
        let (host, mut editor) =
            Host::start_with_track_banks(&source, 122, OutputMode::Headless, banks)?;
        let mut panel = Panel::new(&editor)?;
        let first = panel.bass[0].performance;
        editor.control().send(MidiCommand::Play)?;
        panel.wait_for_controls(&editor, |p| {
            p.bass[1].performance.owner(parameter) == ParameterOwner::Clip
        });
        let index = rack::DIALS
            .iter()
            .position(|&(_, p)| p == parameter)
            .expect("rack dial");
        let dial = panel.artwork.bass_dial(1, index);
        let (x, y) = dial.center;
        panel.press(x, y, false, &mut editor);
        let end = panel.release().expect("dial captured");
        assert_eq!(end.gesture, dial::Gesture::End);
        assert_eq!(end.target.parameter, parameter);
        assert_eq!(
            end.target.entity,
            InstrumentId::parse("tb303_2").expect("instance ID")
        );
        assert_eq!(
            panel.bass[1].performance.owner(parameter),
            ParameterOwner::Clip
        );
        let before = panel.control_values(&editor, &editor.playback());
        panel.press(x, y, false, &mut editor);
        panel.selected.track = 0;
        panel.drag(x - 300.0, y - 1.0, true, &mut editor);
        panel.wait_for_controls(&editor, |p| {
            p.bass[1].performance.owner(parameter) == ParameterOwner::Manual
        });
        let edited = panel.bass[1].performance.base().message(parameter);
        match edited {
            BassMessage::CutoffHz(hz) => {
                let [low, high] = [64, 65].map(|i| f32::from(Parameter::MIDI_CUTOFF[i]));
                assert!((hz - (low + 0.12 * (high - low))).abs() < 0.001);
            }
            BassMessage::Resonance(amount) => assert!((amount - 64.12 / 127.0).abs() < 0.000_001),
            BassMessage::EnvOctaves(octaves) => {
                assert!((octaves - 6.0 * (64.12 / 127.0)).abs() < 0.000_001);
            }
            BassMessage::DecaySeconds(seconds) => {
                assert!((seconds - (0.05 + 1.95 * (64.12 / 127.0))).abs() < 0.000_001);
            }
            _ => return Err("expected a filter edit".into()),
        }
        assert_eq!(panel.bass[1].performance.owner(other), ParameterOwner::Clip);
        assert_eq!(
            panel.bass[1].performance.effective(other),
            other.message(64)
        );
        let after = panel.control_values(&editor, &editor.playback());
        assert_eq!(
            before.position(1, index).round(),
            after.position(1, index).round()
        );
        assert!(Control::Dial(1, index).changed(&before, &after));
        assert_eq!(panel.bass[0].performance, first);
        let cancel = panel.cancel().expect("captured drag");
        assert_eq!(cancel.target, end.target);
        assert_eq!(cancel.gesture, dial::Gesture::Cancel);
        assert!(panel.release().is_none());
        editor.control().send(MidiCommand::Stop)?;
        panel.wait_for_controls(&editor, |p| {
            p.bass[1].performance.owner(parameter) == ParameterOwner::Program
        });
        assert_eq!(panel.bass[1].performance.effective(parameter), edited);
        assert!(
            editor
                .set_instrument_303_parameter(
                    InstrumentId::parse("tb303_3").expect("missing instance"),
                    BassMessage::CutoffHz(750.0)
                )
                .is_err()
        );
        host.shutdown()?;
        Ok(())
    }

    fn click(panel: &mut Panel, editor: &mut Editor, bounds: Bounds) {
        assert!(panel.press(
            bounds.x + bounds.width * 0.5,
            bounds.y + bounds.height - 2.,
            false,
            editor,
        ));
        panel.release();
    }

    #[test]
    fn divider_drag_transfers_height_and_survives_compact_mode()
    -> Result<(), Box<dyn core::error::Error>> {
        let (host, mut editor) = Host::start_with_track_banks(
            RACK_3389,
            122,
            OutputMode::Headless,
            crate::patterns::banks(),
        )?;
        let mut panel = Panel::new(&editor)?;
        let original = panel.layout();
        // Track edges are rounded to logical f32 coordinates after solving.
        let close = |actual: f32, expected: f32| {
            assert!((actual - expected).abs() < 0.001, "{actual} vs {expected}");
        };
        for upper in 0..3 {
            let (gap, pair) = original
                .divider(upper)
                .expect("divider between open editors");
            assert_eq!(pair, [upper, upper + 1]);
            let (x, y) = (gap.x + 1., gap.y + gap.height * 0.5);
            assert!(panel.resize_cursor(x, y));
            panel.press(x, y, false, &mut editor);
            assert!(panel.drag(x, y + 12., false, &mut editor));
            let adjusted = panel.layout();
            for track in 0..4 {
                let delta = if track == upper {
                    12.
                } else if track == upper + 1 {
                    -12.
                } else {
                    0.
                };
                close(
                    adjusted.split_heights[track],
                    original.split_heights[track] + delta,
                );
            }
            // Deliberate overshoot folds the shrinking row alone. Pulling the
            // same handle back before release restores the previous split.
            assert!(panel.drag(x, y + 500., false, &mut editor));
            assert_eq!(panel.manual_folds(), core::array::from_fn(|i| i == pair[1]));
            for track in 0..4 {
                if !pair.contains(&track) {
                    close(panel.layout().row_height(track), original.row_height(track));
                }
            }
            assert!(panel.drag(x, y + 12., false, &mut editor));
            assert_eq!(panel.layout(), adjusted);
            panel.release();
            assert!(!panel.resize_cursor(x, y));
            panel.set_view(RackView::STRIPS);
            assert!((0..4).all(|i| panel.layout().collapsed(i)));
            assert!((0..4).all(|i| panel.layout().divider(i).is_none()));
            panel.set_view(RackView::FULL);
            assert_eq!(panel.layout(), adjusted);
            panel.press(x, y + 12., false, &mut editor);
            panel.drag(x, y, false, &mut editor);
            panel.release();
            for track in 0..4 {
                close(panel.layout().top(track), original.top(track));
                close(panel.layout().row_height(track), original.row_height(track));
            }
        }
        // A fixed strip between two open editors keeps its height.
        click(&mut panel, &mut editor, original.fold_button(1));
        let folded = panel.layout();
        let (gap, pair) = folded.divider(0).expect("divider across the folded strip");
        assert_eq!(pair, [0, 2]);
        let y = gap.y + 4.;
        panel.press(200., y, false, &mut editor);
        panel.drag(200., y - 10., false, &mut editor);
        close(panel.layout().row_height(1), folded.row_height(1));
        close(panel.layout().row_height(3), folded.row_height(3));
        // The intervening strip stays adjacent as the master consumes any
        // height its width-limited neighbors cannot use.
        close(
            panel.layout().top(1),
            panel.layout().top(0) + panel.layout().row_height(0) + 8.,
        );
        host.shutdown()?;
        Ok(())
    }

    #[test]
    fn compact_rack_restores_manual_folds_and_keeps_strip_controls_live()
    -> Result<(), Box<dyn core::error::Error>> {
        let (host, mut editor) = Host::start_with_track_banks(
            RACK_3389,
            122,
            OutputMode::Headless,
            crate::patterns::banks(),
        )?;
        let mut panel = Panel::new(&editor)?;
        let wide = panel.layout();
        click(&mut panel, &mut editor, wide.bank_key(0, 1));
        click(&mut panel, &mut editor, wide.bass_step(0, 15));
        click(&mut panel, &mut editor, wide.bass_key(0, 1));
        let saved = panel.bass_note(&editor, 0);
        click(&mut panel, &mut editor, wide.fold_button(0));
        let folded = panel.layout();
        assert!(folded.collapsed(0));
        assert!(folded.split_heights[2] > wide.split_heights[2]);
        assert!((folded.row_height(2) - wide.row_height(2)).abs() < 0.001);
        let cutoff = panel.tracks[0].knobs[1].midi_value();
        let (x, y) = folded.knob_center(0, 1);
        panel.press(x, y, false, &mut editor);
        panel.drag(x, y - 2., false, &mut editor);
        panel.wait_for_controls(&editor, |p| p.tracks[0].knobs[1].midi_value() == cutoff + 2);
        panel.set_view(RackView::STRIPS);
        assert!(panel.drag.is_none());
        assert!((0..4).all(|i| panel.layout().collapsed(i)));
        assert_eq!(panel.layout.height, COMPACT_HEIGHT);
        let old_toggle = panel.layout.fold_button(3);
        assert!(!panel.press(old_toggle.x + 8., old_toggle.y + 8., false, &mut editor));
        panel.set_view(RackView::FULL);
        assert_eq!(panel.layout(), folded);
        assert!(panel.layout().collapsed(0));
        assert!((1..4).all(|i| !panel.layout().collapsed(i)));
        let toggle_bass = panel.layout().fold_button(0);
        click(&mut panel, &mut editor, toggle_bass);
        assert_eq!(panel.visible_slot(0), 1);
        assert_eq!(panel.bass_step_index(0), 15);
        assert_eq!(panel.bass_note(&editor, 0), saved);
        for track in 0..4 {
            let fold = panel.artwork.fold_button(track);
            let (x, y) = panel
                .layout()
                .face_fit(track)
                .to_surface((fold.x + 8.).into(), (fold.y + 8.).into());
            assert!(panel.press(x as f32, y as f32, false, &mut editor));
            panel.release();
        }
        let strips = panel.layout();
        assert!((0..4).all(|track| strips.collapsed(track)));
        click(&mut panel, &mut editor, strips.bank_key(3, 6));
        assert_eq!(panel.visible_slot(3), 6);
        let volume = strips.fader(3);
        panel.press(volume.x, volume.y + 3., false, &mut editor);
        panel.drag(volume.x + volume.width, volume.y + 3., false, &mut editor);
        assert_eq!(panel.devices.level(3).0, 255);
        panel.release();
        click(&mut panel, &mut editor, strips.fold_button(3));
        assert!(!panel.layout().collapsed(3));
        assert!((0..3).all(|track| panel.layout().collapsed(track)));

        click(&mut panel, &mut editor, wide.master_fx());
        click(
            &mut panel,
            &mut editor,
            wide.footer_bounds(sync_controls::lane_key(1)),
        );
        assert!(!panel.sync.enabled[1]);
        click(
            &mut panel,
            &mut editor,
            wide.footer_right_bounds(sync_controls::RECEIVE),
        );
        assert!(matches!(
            panel.take_sync_job(),
            Some(crate::sync::Job::Receive)
        ));
        host.shutdown()?;
        Ok(())
    }

    #[test]
    fn bass_keys_edit_pitch_independently_of_time_and_remember_both_racks()
    -> Result<(), Box<dyn core::error::Error>> {
        let (host, mut editor) = Host::start_with_editor(RACK_3389, 122, OutputMode::Headless)?;
        let mut panel = Panel::new(&editor)?;
        let layout = panel.layout();
        for track in &panel.tracks[..2] {
            assert_eq!(track.knobs[6].name, "OVERDRIVE");
            let ccs: Vec<_> = track.knobs.iter().map(|k| k.cc).collect();
            assert_eq!(ccs, [104, 74, 71, 12, 75, 16, 17]);
        }
        for (track, detent) in [(0, 2), (1, 1), (0, 0)] {
            let other = 1 - track;
            let previous = panel.tracks[other].muffler;
            click(
                &mut panel,
                &mut editor,
                layout.muffler_switch(track, detent),
            );
            panel.wait_for_controls(&editor, |p| p.tracks[track].muffler == detent);
            assert_eq!(panel.tracks[other].muffler, previous);
        }

        let wave = layout.waveform(0);
        assert!(panel.press(wave.x + wave.width - 2., wave.y + 2., false, &mut editor));
        panel.wait_for_controls(&editor, |p| p.tracks[0].square);
        assert!(panel.press(wave.x + wave.width - 2., wave.y + 2., false, &mut editor));
        assert!(panel.tracks[0].square);
        assert!(panel.press(wave.x + 2., wave.y + 2., false, &mut editor));
        panel.wait_for_controls(&editor, |p| !p.tracks[0].square);

        // Selecting an empty step leaves it silent. Choose its upper C, then
        // select a lower note and come back: the right-hand C must stay visible.
        click(&mut panel, &mut editor, layout.bass_step(0, 1));
        assert!(panel.bass_note(&editor, 0).is_none());
        let base = panel.bass_octave(0);
        click(&mut panel, &mut editor, layout.bass_key(0, 12));
        assert_eq!(
            panel.bass_note(&editor, 0).map(|n| n.number),
            Some(base + 12)
        );
        click(&mut panel, &mut editor, layout.bass_step(0, 0));
        click(&mut panel, &mut editor, layout.bass_step(0, 1));
        assert_eq!(panel.bass_octave(0), base);

        // A sharp wins hit-testing over the natural underneath, while pitch
        // entry preserves both the programmed velocity and the outgoing slide.
        click(
            &mut panel,
            &mut editor,
            layout.bass_action(0, BassAction::Accent),
        );
        click(
            &mut panel,
            &mut editor,
            layout.bass_action(0, BassAction::Slide),
        );
        click(&mut panel, &mut editor, layout.bass_key(0, 1));
        let note = panel.bass_note(&editor, 0).ok_or("missing sharp")?;
        assert_eq!((note.number, note.velocity), (base + 1, 116));
        assert!(panel.pattern(&editor, 0).slide[1]);

        click(&mut panel, &mut editor, layout.bass_step(1, 4));
        assert!(panel.bass_note(&editor, 1).is_none());
        let other_base = panel.bass_octave(1);
        click(
            &mut panel,
            &mut editor,
            layout.bass_action(1, BassAction::OctaveUp),
        );
        click(&mut panel, &mut editor, layout.bass_key(1, 11));
        assert_eq!(
            panel.bass_note(&editor, 1).map(|n| n.number),
            Some(other_base + 23)
        );
        click(
            &mut panel,
            &mut editor,
            layout.bass_action(1, BassAction::Rest),
        );
        assert!(panel.bass_note(&editor, 1).is_none());
        assert_eq!(panel.bass_octave(1), other_base + 12);
        panel.key(KeyCode::Tab, ModifiersState::SHIFT, &mut editor);
        assert_eq!((panel.selected.track, panel.selected.step), (0, 1));
        assert_eq!(panel.bass_note(&editor, 0), Some(note));
        panel.key(KeyCode::Tab, ModifiersState::empty(), &mut editor);
        assert_eq!((panel.selected.track, panel.selected.step), (1, 4));

        // Bases reach MIDI 120. Only C through G are writable there.
        for _ in 0..12 {
            click(
                &mut panel,
                &mut editor,
                layout.bass_action(1, BassAction::OctaveUp),
            );
        }
        assert_eq!(panel.bass_octave(1), 120);
        click(&mut panel, &mut editor, layout.bass_key(1, 12));
        assert!(panel.bass_note(&editor, 1).is_none());
        click(&mut panel, &mut editor, layout.bass_key(1, 7));
        assert_eq!(panel.bass_note(&editor, 1).map(|n| n.number), Some(127));
        host.shutdown()?;
        Ok(())
    }

    #[test]
    fn bass_pitch_and_slide_on_bar_two_stay_in_the_selected_slot()
    -> Result<(), Box<dyn core::error::Error>> {
        let (host, mut editor) = Host::start_with_track_banks(
            RACK_3389,
            122,
            OutputMode::Headless,
            crate::patterns::banks(),
        )?;
        let mut panel = Panel::new(&editor)?;
        let layout = panel.layout();
        let original = panel.pattern(&editor, 0).clone();
        click(&mut panel, &mut editor, layout.bank_key(0, 1));
        let untouched = panel.pattern(&editor, 0).clone();
        click(&mut panel, &mut editor, layout.bank_arrow(0, true));
        click(&mut panel, &mut editor, layout.bass_step(0, 3));
        assert_eq!(panel.selected.step, 19);
        let pitch = panel.bass_octave(0) + 1;
        click(&mut panel, &mut editor, layout.bass_key(0, 1));
        click(
            &mut panel,
            &mut editor,
            layout.bass_action(0, BassAction::Slide),
        );
        let edited = panel.pattern(&editor, 0);
        assert_eq!(edited.steps[19].first().map(|n| n.number), Some(pitch));
        assert_ne!(edited.slide[19], untouched.slide[19]);
        assert_eq!(edited.steps[..STEPS], untouched.steps[..STEPS]);
        assert_eq!(edited.slide[..STEPS], untouched.slide[..STEPS]);
        click(&mut panel, &mut editor, layout.bank_key(0, 0));
        assert_eq!(*panel.pattern(&editor, 0), original);
        click(&mut panel, &mut editor, layout.bank_key(0, 1));
        click(&mut panel, &mut editor, layout.bank_arrow(0, true));
        assert_eq!(panel.bass_note(&editor, 0).map(|n| n.number), Some(pitch));
        host.shutdown()?;
        Ok(())
    }

    #[test]
    fn drum_lane_faders_follow_the_scaled_face_and_leave_steps_alone()
    -> Result<(), Box<dyn core::error::Error>> {
        let (host, mut editor) = Host::start_with_editor(RACK_3389, 122, OutputMode::Headless)?;
        let mut panel = Panel::new(&editor)?;
        panel.set_shell_size(1536., 940.);
        for track in 2..4 {
            let pattern = panel.pattern(&editor, track).clone();
            let fit = panel.layout.face_fit(track);
            for lane in 0..6 {
                let b = panel.artwork.drum_gain(track, lane);
                let y = f64::from(b.y + b.height * 0.5);
                let (x, sy) = fit.to_surface(f64::from(b.x + 1.), y);
                panel.press(x as f32, sy as f32, false, &mut editor);
                let (x, _) = fit.to_surface(f64::from(b.x + b.width + 20.), y);
                panel.drag(x as f32, sy as f32, false, &mut editor);
                panel.release();
                assert_eq!(panel.drum_gains[track - 2][lane], 127);
                assert_eq!(
                    panel.drum_gains[track - 2]
                        .get(lane + 1)
                        .copied()
                        .unwrap_or(64),
                    64
                );
            }
            assert_eq!(*panel.pattern(&editor, track), pattern);
        }
        host.shutdown()?;
        Ok(())
    }

    #[test]
    fn knob_drags_reuse_the_faceplate_and_step_strokes_preserve_other_lanes()
    -> Result<(), Box<dyn core::error::Error>> {
        let (host, mut editor) = Host::start_with_editor(RACK_3389, 122, OutputMode::Headless)?;
        let mut panel = Panel::new(&editor)?;
        let layout = panel.layout();

        let cutoff = panel.tracks[0].knobs[1].midi_value();
        let (x, y) = layout.knob_center(0, 1);
        assert!(!panel.press(x, y, false, &mut editor));
        assert!(!panel.drag(x, y - 12., false, &mut editor));
        panel.wait_for_controls(&editor, |p| {
            p.tracks[0].knobs[1].midi_value() == cutoff + 12
        });
        panel.release();

        // A single pointer event can cross several drum cells. The 808 snare
        // and closed hat on step five must survive painting the kick lane.
        let first = layout.cell(2, 0, 2);
        let last = layout.cell(2, 0, 5);
        assert!(panel.press(first.x + 2., first.y + 2., false, &mut editor));
        assert!(panel.drag(last.x + 2., last.y + 2., false, &mut editor));
        let pattern = panel.pattern(&editor, 2);
        assert!(
            pattern.steps[2..=5]
                .iter()
                .all(|s| s.iter().any(|n| n.number == 36))
        );
        assert!(pattern.steps[4].iter().any(|n| n.number == 38));
        assert!(pattern.steps[4].iter().any(|n| n.number == 42));
        panel.release();

        // Outgoing slide is editable even at the loop boundary.
        click(&mut panel, &mut editor, layout.bass_step(0, 15));
        let was_sliding = panel.pattern(&editor, 0).slide[15];
        click(
            &mut panel,
            &mut editor,
            layout.bass_action(0, BassAction::Slide),
        );
        assert_eq!(panel.pattern(&editor, 0).slide[15], !was_sliding);
        assert!(!panel.press(FASTER.x + 2., FASTER.y + 2., true, &mut editor));
        assert_eq!(editor.tempo(), 132);
        host.shutdown()?;
        Ok(())
    }
}
