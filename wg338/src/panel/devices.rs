//! Fold-away device view. Layout, painting and pointer input use the same controls.
mod model;
#[cfg(test)]
mod tests;
mod view;

use super::{Bounds, Drag, Editor, Knob, RackLayout, midi};
pub(super) use model::Group;
use model::{Device, Field, Rack, TYPES, Unit};
use view::Widgets;
use wavegraph::{
    TrackBinding,
    rack::{Edit, FILTER_PATTERNS, Insert},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Page {
    Master,
    Sends,
    Inserts(usize),
    Beat(usize, Beat),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::panel) enum Beat {
    Echo,
    Flanger,
    Filter,
    Slicer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Page(Page),
    Toggle(Group),
    Field(Group, usize),
    Type(usize, usize),
    ClockMode,
    Input(usize),
    Step(usize, Beat, u8),
    FilterPreset(usize),
}

pub(super) struct Devices {
    rack: Rack,
    page: Option<Page>,
    widgets: Widgets,
    pub(super) readout_revision: u64,
    pub(super) layout_revision: u64,
}

impl Devices {
    pub fn new(editor: &Editor, layout: RackLayout, bindings: [TrackBinding; 4]) -> Self {
        let mut devices = Self {
            rack: Rack::new(editor, bindings),
            page: Some(Page::Master),
            widgets: Widgets::default(),
            readout_revision: 0,
            layout_revision: 0,
        };
        devices.refresh(layout);
        devices
    }

    pub fn open(&self) -> bool {
        self.page.is_some()
    }

    pub fn master_open(&self) -> bool {
        matches!(self.page, Some(Page::Master | Page::Sends))
    }
    pub fn track_open(&self, t: usize) -> bool {
        matches!(self.page, Some(Page::Inserts(i) | Page::Beat(i,_)) if i==t)
    }

    pub fn show(&mut self, page: Page, layout: RackLayout) {
        let close = match page {
            Page::Master | Page::Sends => self.master_open(),
            Page::Inserts(t) | Page::Beat(t, _) => self.track_open(t),
        };
        self.page = (!close).then_some(page);
        self.refresh(layout);
    }

    pub fn refresh_layout(&mut self, layout: RackLayout) {
        self.widgets.build(self.page, &mut self.rack, layout);
    }

    fn refresh(&mut self, layout: RackLayout) {
        self.refresh_layout(layout);
        self.layout_revision = self.layout_revision.wrapping_add(1);
        self.readout_revision = self.readout_revision.wrapping_add(1);
    }

    pub(super) fn load_bass_preset(
        &mut self,
        track: usize,
        preset: wavegraph_303::FactoryPreset,
        editor: &Editor,
        layout: RackLayout,
    ) -> std::io::Result<()> {
        editor.load_track_303_preset(super::TRACKS[track], preset)?;
        let rack = preset.rack();
        let ch = &mut self.rack.channels[track];
        ch.slots = Insert::bass_preset(preset).map(Device::Slot);
        ch.beat[2] = Device::Slicer(rack.slicer);
        ch.slice = rack.slicer_steps;
        ch.echo = rack.echo_steps;
        if let Device::Sends(levels) = &mut ch.sends {
            levels[1] = rack.echo_send;
            if rack.spatial {
                levels[0] = 0;
            }
        }
        if self.track_open(track) || self.page == Some(Page::Sends) {
            self.refresh(layout);
        }
        Ok(())
    }

    pub fn sends(&self, t: usize) -> [Knob; 2] {
        let Device::Sends(levels) = self.rack.channels[t].sends else {
            unreachable!()
        };
        core::array::from_fn(|i| {
            Knob::from_midi(
                ["Reverb", "Delay"][i],
                20 + 4 * i as u8 + self.rack.bindings[t].input,
                midi(f32::from(levels[i]) / 128.),
            )
        })
    }

    pub fn set_send(
        &mut self,
        t: usize,
        index: usize,
        value: u8,
        editor: &Editor,
    ) -> std::io::Result<()> {
        let level = (i16::from(value) * 128 + 63) / 127;
        self.set_field(Group::Sends(t), index, level, editor)
    }

    fn change(
        &mut self,
        group: Group,
        next: Device,
        field: Option<usize>,
        editor: &Editor,
    ) -> std::io::Result<()> {
        let node = group.node(editor, &self.rack).ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::InvalidInput, "missing rack effect")
        })?;
        editor.edit_effect_at(node, next.edit(group, field, &self.rack))?;
        *self.rack.device(group) = next;
        Ok(())
    }

    pub(super) fn set_field(
        &mut self,
        group: Group,
        index: usize,
        value: i16,
        editor: &Editor,
    ) -> std::io::Result<()> {
        let mut next = *self.rack.device(group);
        let mut n = 0;
        next.fields(|f| {
            let v = if n == index { value } else { f.value };
            n += 1;
            v
        });
        if next != *self.rack.device(group) {
            self.change(group, next, Some(index), editor)?;
            if self.widgets.update_field(group, index, value) {
                self.readout_revision = self.readout_revision.wrapping_add(1);
            }
        }
        Ok(())
    }

    pub fn press(
        &mut self,
        x: f32,
        y: f32,
        shift: bool,
        editor: &Editor,
        layout: RackLayout,
    ) -> std::io::Result<(bool, Option<Drag>)> {
        let Some((action, bounds, field)) = self.widgets.hit(x, y) else {
            return Ok((false, None));
        };
        let previous = shift || x < bounds.x + bounds.width * 0.35;
        match action {
            Action::Page(page) => self.page = Some(page),
            Action::Field(group, index) => {
                let f = field.expect("dial hit");
                if f.unit == Unit::Volume {
                    self.fader(group, bounds, f.max, x, editor)?;
                    return Ok((false, Some(Drag::Fader(group, bounds, f.max))));
                }
                if matches!(f.unit, Unit::Choices(_) | Unit::Beats) {
                    let next = f.min
                        + (f.value - f.min + if previous { -1 } else { 1 })
                            .rem_euclid(f.max - f.min + 1);
                    self.set_field(group, index, next, editor)?;
                    return Ok((false, None));
                }
                return Ok((
                    false,
                    Some(Drag::Device {
                        group,
                        index,
                        y,
                        value: f32::from(f.value),
                        range: f.max - f.min,
                        min: f.min,
                    }),
                ));
            }
            Action::Toggle(group) => {
                let mut next = *self.rack.device(group);
                if let Some(on) = next.enabled() {
                    *on = !*on;
                }
                self.change(group, next, None, editor)?;
            }
            Action::Type(t, s) => {
                let group = Group::Insert(t, s);
                let Device::Slot(current) = *self.rack.device(group) else {
                    unreachable!()
                };
                let i = type_index(current);
                let next = (i + if previous { TYPES.len() - 1 } else { 1 }) % TYPES.len();
                let settings = match (t, TYPES[next].0) {
                    (2 | 3, "saturator") => {
                        Insert::Saturator(wavegraph::rack::SaturatorControls::INITIAL)
                    }
                    (_, name) => Insert::named(name).expect("insert catalog"),
                };
                self.change(group, Device::Slot(settings), None, editor)?;
            }
            Action::ClockMode => {
                let group = Group::Master(1);
                let mut next = *self.rack.device(group);
                if let Device::Delay { ref mut beat, .. } = next {
                    *beat = !*beat;
                }
                self.change(group, next, Some(0), editor)?;
            }
            Action::Input(t) => {
                let open = !self.rack.channels[t].echo_open;
                let mixer = self.rack.bindings[t].mixer;
                editor.edit_effect_at(mixer, Edit::EchoInput(open))?;
                for (channel, binding) in self.rack.channels.iter_mut().zip(&self.rack.bindings) {
                    if binding.mixer == mixer {
                        channel.echo_open = open;
                    }
                }
            }
            Action::Step(t, Beat::Echo, step) => {
                let mut p = self.rack.channels[t].echo;
                p.toggle(step);
                let binding = self.rack.bindings[t];
                editor.edit_effect_at(binding.mixer, Edit::EchoPattern(binding.input, p))?;
                self.rack.channels[t].echo = p;
            }
            Action::Step(t, Beat::Slicer, step) => {
                let mut p = self.rack.channels[t].slice;
                p.toggle(step);
                editor.edit_effect_at(self.rack.bindings[t].strip, Edit::SlicePattern(p))?;
                self.rack.channels[t].slice = p;
            }
            Action::Step(t, Beat::Filter, step) => {
                let mut accents = self.rack.channels[t].filter;
                let n = usize::from(step);
                let original = self.rack.channels[t]
                    .preset
                    .map_or(0, |p| FILTER_PATTERNS[p].accents[n]);
                accents[n] = match (accents[n], original) {
                    (0, 0) => 127,
                    (0, velocity) => velocity,
                    _ => 0,
                };
                editor.edit_effect_at(self.rack.bindings[t].strip, Edit::FilterPattern(accents))?;
                self.rack.channels[t].filter = accents;
            }
            Action::Step(_, Beat::Flanger, _) => unreachable!(),
            Action::FilterPreset(t) => {
                let current = self.rack.channels[t].preset;
                let n = current.map_or(if shift { 7 } else { 0 }, |i| {
                    (i + if shift { 7 } else { 1 }) % 8
                });
                let accents = FILTER_PATTERNS[n].accents;
                editor.edit_effect_at(self.rack.bindings[t].strip, Edit::FilterPattern(accents))?;
                self.rack.channels[t].filter = accents;
                self.rack.channels[t].preset = Some(n);
            }
        }
        self.refresh(layout);
        Ok((true, None))
    }

    pub fn drag(
        &mut self,
        drag: Drag,
        y: f32,
        shift: bool,
        editor: &Editor,
    ) -> std::io::Result<Drag> {
        let Drag::Device {
            group,
            index,
            y: previous,
            value,
            range,
            min,
        } = drag
        else {
            unreachable!()
        };
        let scale = f32::from(range) / 128.;
        let value = (value + (previous - y) * scale * if shift { 0.12 } else { 1. })
            .clamp(f32::from(min), f32::from(min + range));
        self.set_field(group, index, value.round() as i16, editor)?;
        Ok(Drag::Device {
            group,
            index,
            y,
            value,
            range,
            min,
        })
    }

    pub fn level(&self, t: usize) -> (u8, bool) {
        let Device::Level { gain, on } = self.rack.channels[t].level else {
            unreachable!()
        };
        (gain, on)
    }

    pub fn fader(
        &mut self,
        group: Group,
        b: Bounds,
        max: i16,
        x: f32,
        editor: &Editor,
    ) -> std::io::Result<()> {
        let gain = ((x - b.x - 9.) / (b.width - 18.)).clamp(0., 1.);
        self.set_field(group, 0, (gain * f32::from(max)).round() as i16, editor)
    }

    pub fn echo_interval(&self, bpm: u16) -> core::time::Duration {
        let Device::Delay {
            beat, beats, ms, ..
        } = self.rack.master[1]
        else {
            unreachable!()
        };
        let ms = if beat {
            beats.frames(bpm, (1000, 1)).unwrap_or(0)
        } else {
            u64::from(ms)
        };
        core::time::Duration::from_millis(ms)
    }
}

fn type_index(insert: Insert) -> usize {
    match insert {
        Insert::None => 0,
        Insert::Compressor { .. } => 1,
        Insert::Saturator(_) => 2,
        Insert::Phaser(_) => 3,
        Insert::Flanger(_) => 4,
        Insert::Eq(_) => 5,
        Insert::Chorus(_) => 6,
    }
}

impl RackLayout {
    pub(super) fn channel_fx(&self, t: usize) -> Bounds {
        Bounds::new(175., self.top(t) + 4., 27., 22.)
    }
}
