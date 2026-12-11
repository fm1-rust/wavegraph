//! Store the rack's control values in faceplate order, including bypass and gates.
use super::{Area, Device, Devices, Edit, Editor, Group, RackLayout, TYPES, type_index};
use crate::panel::project::{
    drain,
    wire::{Reader, Writer},
};
use std::io;
use wavegraph::{
    Session,
    rack::{Insert, StepPattern},
};

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid rack settings")
}

impl Devices {
    fn project_groups(&self) -> Vec<(Group, Device)> {
        let mut groups = Vec::new();
        groups.extend(
            self.rack
                .master
                .iter()
                .enumerate()
                .map(|(i, &d)| (Group::Master(i), d)),
        );
        for (t, c) in self.rack.channels.iter().enumerate() {
            groups.extend([
                (Group::Level(t), c.level),
                (Group::Sends(t), c.sends),
                (Group::Clock(t), c.clock),
            ]);
            groups.extend(
                c.slots
                    .iter()
                    .enumerate()
                    .map(|(i, &d)| (Group::Insert(t, i), d)),
            );
            groups.extend(
                c.beat
                    .iter()
                    .enumerate()
                    .map(|(i, &d)| (Group::Beat(t, i), d)),
            );
        }
        groups
    }

    pub(in crate::panel) fn write_project(&self, w: &mut Writer) {
        for (_, mut device) in self.project_groups() {
            if let Device::Slot(s) = device {
                w.byte(type_index(s) as u8);
            }
            if let Device::Delay {
                beat, beats, ms, ..
            } = device
            {
                w.flag(beat);
                w.byte(
                    (0..13)
                        .find(|&i| super::model::division(i.into()) == beats)
                        .expect("known beat division"),
                );
                w.word(ms);
            }
            if let Some(on) = device.enabled() {
                w.flag(*on);
            }
            device.fields(|f| {
                w.int(f.value);
                f.value
            });
        }
        for c in &self.rack.channels {
            let bits = |p: StepPattern| (0..16).fold(0, |v, i| v | (u16::from(p.active(i)) << i));
            w.word(bits(c.echo));
            w.flag(c.echo_open);
            w.word(bits(c.slice));
            w.0.extend(c.filter);
            w.byte(c.preset.map_or(255, |i| i as u8));
        }
    }

    pub(in crate::panel) fn read_project(
        &mut self,
        r: &mut Reader<'_>,
        editor: &Editor,
        session: &mut Session,
        layout: RackLayout,
    ) -> io::Result<()> {
        for (group, mut device) in self.project_groups() {
            if let Device::Slot(slot) = &mut device {
                *slot = Insert::named(TYPES.get(usize::from(r.byte()?)).ok_or_else(invalid)?.0)
                    .ok_or_else(invalid)?;
            }
            if let Device::Delay {
                beat, beats, ms, ..
            } = &mut device
            {
                *beat = r.flag()?;
                let i = r.byte()?;
                *ms = r.word()?;
                if i >= 13 || !(1..=2000).contains(ms) {
                    return Err(invalid());
                }
                *beats = super::model::division(i.into());
            }
            if let Some(on) = device.enabled() {
                *on = r.flag()?;
            }
            let mut valid = true;
            let mut fields = 0;
            device.fields(|f| {
                fields += 1;
                if let Ok(n) = r.int()
                    && (f.min..=f.max).contains(&n)
                {
                    n
                } else {
                    valid = false;
                    f.value
                }
            });
            if !valid {
                return Err(invalid());
            }
            if device != *self.rack.device(group) {
                for i in 0..fields {
                    self.change(group, device, Some(i), editor)?;
                }
                if !matches!(device, Device::Sends(_)) {
                    self.change(group, device, None, editor)?;
                }
                drain(session)?;
            }
        }
        for (c, binding) in self.rack.channels.iter_mut().zip(self.rack.bindings) {
            c.echo = StepPattern::from_bits(r.word()?);
            c.echo_open = r.flag()?;
            c.slice = StepPattern::from_bits(r.word()?);
            c.filter = r.array()?;
            if c.filter.iter().any(|&v| v > 127) {
                return Err(invalid());
            }
            c.preset = match r.byte()? {
                255 => None,
                n @ 0..=7 => Some(usize::from(n)),
                _ => return Err(invalid()),
            };
            for (node, edit) in [
                (binding.mixer, Edit::EchoInput(c.echo_open)),
                (binding.mixer, Edit::EchoPattern(binding.input, c.echo)),
                (binding.strip, Edit::SlicePattern(c.slice)),
                (binding.strip, Edit::FilterPattern(c.filter)),
            ] {
                editor.edit_effect_at(node, edit)?;
            }
        }
        for area in Area::ALL {
            self.refresh(area, layout);
        }
        Ok(())
    }
}
