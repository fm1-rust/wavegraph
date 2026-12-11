//! The organ's statically linkable rack definition.
extern crate alloc;
use crate::{Message, Organ, Params, Voicing};
use alloc::{boxed::Box, string::String, vec::Vec};
use core::ops::Range;
use wavegraph_core::{Port, Process, ProcessContext, midi::MidiMessage};
use wavegraph_instrument::{
    self as catalog, Control, DialPanel, Instrument, InstrumentDefinition, Message as Input, Notes,
    Setting, Snapshot, Sound,
};
use wavegraph_sample::I24;
use wavegraph_ui::Colorable;

const TONE: u16 = 74;
const PERCUSSION: u16 = 16;
const DECAY: u16 = 75;
const RELEASE: u16 = 72;
const VOICING: u16 = 80;

fn native(s: Setting) -> Option<Message> {
    Some(match s.id {
        TONE => Message::Tone(catalog::byte(s.value, 127)?),
        PERCUSSION => Message::Percussion(catalog::byte(s.value, 127)?),
        DECAY => Message::DecayMs(milliseconds(s.value, 5..=500)?),
        RELEASE => Message::ReleaseMs(milliseconds(s.value, 0..=1000)?),
        VOICING => Message::Voicing(match s.value {
            0. => Voicing::House,
            1. => Voicing::Analog,
            _ => return None,
        }),
        _ => return None,
    })
}
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "Accept only exact millisecond values in the declared range."
)]
fn milliseconds(value: f32, range: core::ops::RangeInclusive<u16>) -> Option<u16> {
    let ms = value as u16;
    (range.contains(&ms) && value == f32::from(ms)).then_some(ms)
}
use catalog::nearest_integer as nearest;

#[allow(
    clippy::arithmetic_side_effects,
    reason = "Panel motion and native ranges are finite and bounded."
)]
const CONTROLS: &[Control] = &[
    Control {
        id: TONE,
        label: "TONE",
        position: |v| v,
        value: nearest,
    },
    Control {
        id: PERCUSSION,
        label: "PERCUSSION",
        position: |v| v,
        value: nearest,
    },
    Control {
        id: DECAY,
        label: "DECAY",
        position: |v| (v - 5.) * 127. / 495.,
        value: |p| nearest(5. + p * 495. / 127.),
    },
    Control {
        id: RELEASE,
        label: "RELEASE",
        position: |v| v * 127. / 1000.,
        value: |p| nearest(p * 1000. / 127.),
    },
    Control {
        id: VOICING,
        label: "VOICING",
        position: |v| v * 127.,
        value: |p| if p < 64. { 0. } else { 1. },
    },
];

/// Register the four-voice house organ with a rack application.
pub static INSTRUMENT: InstrumentDefinition = InstrumentDefinition {
    kind: "organ",
    name: "M1 House Organ",
    inputs: &[],
    outputs: &["out"],
    notes: Notes::Pitched,
    parameters: CONTROLS,
    faceplate: &DialPanel {
        title: "M1 HOUSE ORGAN",
        colors: Organ::COLOR_SCHEME,
        columns: 3,
        controls: CONTROLS,
    },
    preset: |_| None,
    accepts: |s| native(s).is_some(),
    create: |rate, options| {
        let mut organ = Organ::new(rate, 1).ok_or("invalid organ sample rate")?;
        for (key, value) in options {
            let id = match key.as_str() {
                "tone" => TONE,
                "percussion" => PERCUSSION,
                "release" => RELEASE,
                "decay" => DECAY,
                _ => return Err(alloc::format!("unknown organ option {key}")),
            };
            let v = value
                .parse::<f32>()
                .map_err(|_| alloc::format!("invalid {key}"))?;
            organ.apply(
                native(Setting { id, value: v }).ok_or_else(|| alloc::format!("invalid {key}"))?,
            );
        }
        Ok(Box::new(organ))
    },
};

impl Sound for Params {
    fn value(&self, id: u16) -> Option<f32> {
        Some(match id {
            TONE => f32::from(self.tone),
            PERCUSSION => f32::from(self.percussion),
            DECAY => f32::from(self.decay_ms),
            RELEASE => f32::from(self.release_ms),
            VOICING => {
                if self.voicing == Voicing::House {
                    0.
                } else {
                    1.
                }
            }
            _ => return None,
        })
    }
    fn save(&self) -> Vec<u8> {
        catalog::save_settings(CONTROLS.iter().filter_map(|c| {
            Some(Setting {
                id: c.id,
                value: self.value(c.id)?,
            })
        }))
    }
}
impl Organ {
    fn catalog_input(&mut self, m: Input) {
        let message = match m {
            Input::Midi(MidiMessage::On(n)) | Input::Slide(n) => Message::NoteOn {
                note: n.number,
                velocity: n.velocity,
            },
            Input::Midi(MidiMessage::Off(n)) => Message::NoteOff(n),
            Input::Midi(MidiMessage::Control(120, _)) | Input::Reset => Message::Reset,
            Input::Midi(MidiMessage::Control(123, _)) => Message::AllNotesOff,
            Input::Set(s) => {
                let Some(m) = native(s) else { return };
                m
            }
            Input::Midi(MidiMessage::Control(cc, v)) | Input::ClipControl(cc, v) => {
                let Some(control) = CONTROLS.iter().find(|c| c.id == u16::from(cc)) else {
                    return;
                };
                let Some(m) = native(control.setting(f32::from(v))) else {
                    return;
                };
                m
            }
            Input::EndClip | Input::Preset(_) => return,
        };
        self.apply(message);
    }
    fn catalog_render(&mut self, outputs: &mut [&mut [I24]], range: Range<usize>) {
        self.render(&mut outputs[0][range]);
    }
}
impl Process<Input, I24> for Organ {
    fn inlets(&self) -> &[Port] {
        &[Port::Message]
    }
    fn outlets(&self) -> &[Port] {
        &[Port::Signal]
    }
    fn process(&mut self, cx: &mut ProcessContext<'_, '_, Input, I24>) {
        catalog::render_events(self, cx, Self::catalog_input, Self::catalog_render);
    }
}
impl Instrument for Organ {
    fn capture(&self, target: &mut Snapshot) {
        target.store(self.params())
    }
    fn restore(&mut self, sound: &[u8]) -> Result<(), String> {
        for s in catalog::load_settings(sound, INSTRUMENT.accepts)? {
            self.catalog_input(Input::Set(s));
        }
        Ok(())
    }
}
