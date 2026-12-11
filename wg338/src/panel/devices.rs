//! Persistent mixer strips, effects shelves, and master bus.
mod model;
#[cfg(test)]
mod tests;
mod view;

use super::{Bounds, Drag, Editor, RackLayout, midi};
pub(super) use model::Group;
use model::{Device, Field, Rack, TYPES, Unit};
use view::Widgets;
use wavegraph::{
    TrackBinding,
    rack::{Edit, FILTER_PATTERNS, Insert},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Area {
    Master,
    Mixer(usize),
    Effects(usize),
    Gates(usize),
}

impl Area {
    pub(crate) const ALL: [Self; 13] = [
        Self::Master,
        Self::Mixer(0),
        Self::Mixer(1),
        Self::Mixer(2),
        Self::Mixer(3),
        Self::Effects(0),
        Self::Effects(1),
        Self::Effects(2),
        Self::Effects(3),
        Self::Gates(0),
        Self::Gates(1),
        Self::Gates(2),
        Self::Gates(3),
    ];

    pub(crate) const fn index(self) -> usize {
        match self {
            Self::Master => 0,
            Self::Mixer(t) => 1 + t,
            Self::Effects(t) => 5 + t,
            Self::Gates(t) => 9 + t,
        }
    }

    pub(crate) fn bounds(self, layout: RackLayout) -> Bounds {
        match self {
            Self::Master => layout.master_tray(),
            Self::Mixer(t) => layout.mixer(t),
            Self::Effects(t) => layout.effects(t),
            Self::Gates(t) => layout.gates(t),
        }
    }

    pub(super) fn at(layout: RackLayout, x: f32, y: f32) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|a| a.bounds(layout).contains(x, y))
    }

    fn group(group: Group) -> Self {
        match group {
            Group::Master(_) => Self::Master,
            Group::Level(t) | Group::Sends(t) => Self::Mixer(t),
            Group::Insert(t, _) | Group::Beat(t, _) | Group::Clock(t) => Self::Effects(t),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::panel) enum Beat {
    Echo,
    Filter,
    Slicer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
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
    widgets: [Widgets; 13],
    pub(super) revision: [u64; 13],
}

impl Devices {
    pub fn new(editor: &Editor, layout: RackLayout, bindings: [TrackBinding; 4]) -> Self {
        let mut devices = Self {
            rack: Rack::new(editor, bindings),
            widgets: Default::default(),
            revision: [0; 13],
        };
        devices.refresh_layout(layout);
        devices
    }

    pub fn refresh_layout(&mut self, layout: RackLayout) {
        for area in Area::ALL {
            let bounds = area.bounds(layout);
            let widget = &mut self.widgets[area.index()];
            if !widget.place(area, bounds) {
                widget.build(area, &self.rack, layout);
            }
        }
    }

    fn refresh(&mut self, area: Area, layout: RackLayout) {
        let i = area.index();
        self.widgets[i].build(area, &self.rack, layout);
        self.revision[i] = self.revision[i].wrapping_add(1);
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
        for area in [Area::Mixer(track), Area::Effects(track), Area::Gates(track)] {
            self.refresh(area, layout);
        }
        Ok(())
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
            let i = Area::group(group).index();
            if self.widgets[i].update_field(group, index, value) {
                self.revision[i] = self.revision[i].wrapping_add(1);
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
        let Some(area) = Area::at(layout, x, y) else {
            return Ok((false, None));
        };
        let Some((action, bounds, field)) = self.widgets[area.index()].hit(x, y) else {
            return Ok((false, None));
        };
        let previous = shift || x < bounds.x + bounds.width * 0.35;
        match action {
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
        if let Action::Input(t) = action {
            for i in 0..4 {
                if self.rack.bindings[t].mixer == self.rack.bindings[i].mixer {
                    self.refresh(Area::Gates(i), layout);
                }
            }
        } else {
            self.refresh(area, layout);
        }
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

    #[cfg(test)]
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
