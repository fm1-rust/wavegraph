//! Instrument adapters for the desktop patch's common MIDI inlet and Q23 signal buses.

use alloc::rc::Rc;
use core::{cell::Cell, ops::RangeInclusive};
use wavegraph_303::{Message as BassMessage, Muffler, Parameter, Performance, Tb303, Waveform};
use wavegraph_808::{Controls, Tr808};
use wavegraph_909::{Controls as DrumControls, Samples, Tr909};
use wavegraph_compiler::{Node, NodeSpec};
use wavegraph_core::{Port, Process, ProcessContext, midi::MidiMessage, parameter::ManualPolicy};
use wavegraph_sample::I24;

use crate::nodes::Message;
use crate::rack::DRUM_GAIN_CCS;

pub(crate) fn spec(kind: &str) -> Option<(&'static str, NodeSpec)> {
    const VOICES: [(&str, &[&str]); 3] = [
        ("tb303", &["out"]),
        ("tr808", &["out", "kick"]),
        ("tr909", &["out", "kick"]),
    ];
    let (name, outputs) = VOICES.into_iter().find(|(name, _)| *name == kind)?;
    Some((
        name,
        NodeSpec {
            inputs: &[],
            outputs,
        },
    ))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum InstrumentControls {
    Tb303(Performance),
    Tr909(DrumControls),
}

pub(crate) type ControlProbe = Rc<Cell<InstrumentControls>>;

pub(crate) enum Voice {
    Bass {
        synth: Box<Tb303>,
        slide: bool,
        performance: Performance,
        observer: Option<ControlProbe>,
    },
    Kit808 {
        kit: Tr808,
        controls: Controls,
    },
    Kit909 {
        kit: Tr909<'static>,
        observer: Option<ControlProbe>,
    },
}

fn parameter<T: core::str::FromStr + PartialOrd + core::fmt::Display>(
    key: &str,
    text: &str,
    range: RangeInclusive<T>,
) -> Result<T, String> {
    text.parse()
        .ok()
        .filter(|v| range.contains(v))
        .ok_or_else(|| {
            format!(
                "{key} must be between {} and {}",
                range.start(),
                range.end()
            )
        })
}

impl Voice {
    #[allow(
        clippy::cast_precision_loss,
        reason = "Desktop audio rates fit the 24-bit f32 significand."
    )]
    pub(crate) fn new(node: &Node, sample_rate: u32) -> Result<Self, String> {
        // The sequencer parses steps on the control thread.
        let options = node.options.iter().filter(|(key, _)| key != "steps");
        match node.kind.as_str() {
            "tb303" => {
                // Reserve headroom before converting resonant peaks to Q23.
                let mut synth = Box::new(
                    Tb303::new(sample_rate as f32)
                        .with_compact_ladder()
                        .with_output_gain(0.125)
                        .with_idle_suspension(),
                );
                for (key, value) in options {
                    synth.apply(bass_option(key, value)?);
                }
                Ok(Self::Bass {
                    performance: Performance::new(synth.program()).ok_or("invalid 303 program")?,
                    synth,
                    slide: false,
                    observer: None,
                })
            }
            "tr808" => {
                let mut kit = Tr808::new(sample_rate, 1).ok_or("invalid TR-808 sample rate")?;
                let mut controls = Controls::INITIAL;
                for (key, value) in options {
                    let field = match key.as_str() {
                        "kick_tone" => &mut controls.kick_tone,
                        "kick_decay" => &mut controls.kick_decay,
                        "snare_tone" => &mut controls.snare_tone,
                        "snappy" => &mut controls.snappy,
                        _ => return Err(format!("unknown tr808 option {key}")),
                    };
                    *field = parameter(key, value, 0..=127)?;
                    kit.send(wavegraph_808::Message::Controls(controls));
                }
                Ok(Self::Kit808 { kit, controls })
            }
            "tr909" => {
                // These CC0 cymbal recordings are played at one sample per graph frame.
                if sample_rate != 44_100 {
                    return Err("the TR-909 sample bank requires a 44100 Hz graph".into());
                }
                let mut kit = Tr909::with_decay(Samples::X0XPROC1, sample_rate, 1, 55)
                    .ok_or("invalid TR-909 sample bank")?;
                for (key, value) in options {
                    if key != "decay" {
                        return Err(format!("unknown tr909 option {key}"));
                    }
                    kit.set_decay([parameter(key, value, 0..=100)?; 3]);
                }
                Ok(Self::Kit909 {
                    kit,
                    observer: None,
                })
            }
            kind => Err(format!("unknown instrument {kind}")),
        }
    }

    pub(crate) fn observe_controls(&mut self) -> Option<ControlProbe> {
        let (settings, observer) = match self {
            Self::Bass {
                performance,
                observer,
                ..
            } => (InstrumentControls::Tb303(*performance), observer),
            Self::Kit909 { kit, observer } => (InstrumentControls::Tr909(kit.controls()), observer),
            Self::Kit808 { .. } => return None,
        };
        Some(Rc::clone(
            observer.get_or_insert_with(|| Rc::new(Cell::new(settings))),
        ))
    }

    fn apply(&mut self, message: Message) {
        use MidiMessage::{Control, Off, On};
        if let Self::Bass {
            synth, performance, ..
        } = self
        {
            match message {
                Message::BassPreset(preset, _) => {
                    performance.recall(preset, |setting| synth.apply(setting));
                    return;
                }
                Message::BassParameter(setting) => {
                    if let Some(p) = Parameter::from_message(setting)
                        && performance.effective(p) != setting
                        && let Some(edit) = performance.edit(setting, ManualPolicy::TakeOver)
                    {
                        synth.apply(edit);
                    }
                    return;
                }
                Message::ClipControl(cc, value) => {
                    if let Some(setting) =
                        Parameter::from_cc(cc).and_then(|p| performance.automate(p, value))
                    {
                        synth.apply(setting);
                    }
                    return;
                }
                Message::EndClip | Message::Start | Message::Stop => {
                    performance.release_clip(|setting| synth.apply(setting));
                }
                _ => {}
            }
        }
        let midi = match message {
            Message::Drum909Parameter(setting) => {
                if let Self::Kit909 { kit, .. } = self {
                    kit.apply_setting(setting);
                }
                return;
            }
            Message::Midi(midi) => midi,
            Message::ClipControl(cc, value) => Control(cc, value),
            Message::Slide(note) => On(note),
            Message::Tempo(_)
            | Message::EndClip
            | Message::Pause
            | Message::Resume
            | Message::Effect(_)
            | Message::BassParameter(_)
            | Message::BassPreset(..) => return,
            Message::Start | Message::Stop => Control(123, 0),
        };
        match self {
            Self::Bass {
                synth,
                slide,
                performance,
                ..
            } => {
                let message = match midi {
                    On(note) => BassMessage::NoteOn {
                        note: note.number,
                        accent: note.velocity >= 100,
                        slide: *slide || matches!(message, Message::Slide(_)),
                    },
                    Off(note) => BassMessage::NoteOff(note),
                    Control(120 | 123, _) => {
                        *slide = false;
                        BassMessage::Reset
                    }
                    Control(102, value) => {
                        *slide = value >= 64;
                        return;
                    }
                    Control(cc, value) => {
                        let Some(setting) = Parameter::from_cc(cc)
                            .and_then(|p| performance.manual(p, value, ManualPolicy::TakeOver))
                        else {
                            return;
                        };
                        setting
                    }
                };
                synth.apply(message);
            }
            Self::Kit808 { kit, controls } => match midi {
                On(note) => {
                    if let Some(hit) = wavegraph_808::Message::note_on(note.number, note.velocity) {
                        kit.send(hit);
                    }
                }
                Control(120 | 123, _) => kit.send(wavegraph_808::Message::Stop),
                Control(cc, value) if DRUM_GAIN_CCS.contains(&cc) => {
                    let lane = usize::from(cc.saturating_sub(DRUM_GAIN_CCS.start));
                    kit.set_gain(wavegraph_808::Voice::ALL[lane], value);
                }
                Control(cc, value) => {
                    match cc {
                        74 => controls.kick_tone = value,
                        75 => controls.kick_decay = value,
                        71 => controls.snare_tone = value,
                        16 => controls.snappy = value,
                        _ => return,
                    }
                    kit.send(wavegraph_808::Message::Controls(*controls));
                }
                _ => (),
            },
            Self::Kit909 { kit, .. } => match midi {
                On(note) => kit.note_on(note),
                Control(120 | 123, _) => kit.stop(),
                Control(cc, value) if DRUM_GAIN_CCS.contains(&cc) => {
                    let lane = usize::from(cc.saturating_sub(DRUM_GAIN_CCS.start));
                    kit.set_gain(wavegraph_909::Voice::ALL[lane], value);
                }
                Control(cc, value) => kit.control_change(cc, value),
                _ => (),
            },
        }
    }

    fn render(&mut self, outputs: &mut [&mut [I24]], frames: core::ops::Range<usize>) {
        if frames.is_empty() {
            return;
        }
        match self {
            Self::Bass { synth, .. } => synth.process(&mut ProcessContext {
                frames: frames.len(),
                inputs: &[],
                outputs: &mut [&mut outputs[0][frames]],
                events: &[],
                emit: &mut Err,
            }),
            Self::Kit808 { kit, .. } => {
                let (mix, kick) = outputs.split_at_mut(1);
                kit.render_mix_kick(&mut mix[0][frames.clone()], &mut kick[0][frames]);
            }
            Self::Kit909 { kit, .. } => {
                let (mix, kick) = outputs.split_at_mut(1);
                kit.render_driven_mix(&mut mix[0][frames.clone()], &mut kick[0][frames], [192; 5]);
            }
        }
    }
}

impl Process<Message, I24> for Voice {
    fn inlets(&self) -> &[Port] {
        &[Port::Message]
    }

    fn outlets(&self) -> &[Port] {
        match self {
            Self::Bass { .. } => &[Port::Signal],
            Self::Kit808 { .. } | Self::Kit909 { .. } => &[Port::Signal; 2],
        }
    }

    fn process(&mut self, cx: &mut ProcessContext<'_, '_, Message, I24>) {
        let mut start = 0;
        for event in cx.events {
            self.render(cx.outputs, start..event.frame);
            self.apply(event.message);
            start = event.frame;
        }
        self.render(cx.outputs, start..cx.frames);
        if !cx.events.is_empty() {
            match self {
                Self::Bass {
                    performance,
                    observer: Some(probe),
                    ..
                } => probe.set(InstrumentControls::Tb303(*performance)),
                Self::Kit909 {
                    kit,
                    observer: Some(probe),
                } => probe.set(InstrumentControls::Tr909(kit.controls())),
                _ => {}
            }
        }
    }
}

fn bass_option(key: &str, value: &str) -> Result<BassMessage, String> {
    Ok(match key {
        "wave" => BassMessage::Waveform(match value {
            "square" => Waveform::Square,
            "saw" => Waveform::Sawtooth,
            _ => return Err("wave must be saw or square".into()),
        }),
        "cutoff" => BassMessage::CutoffHz(parameter(key, value, 62.0..=8000.0)?),
        "resonance" => BassMessage::Resonance(parameter(key, value, 0.0..=1.0)?),
        "env" => BassMessage::EnvOctaves(parameter(key, value, 0.0..=6.0)?),
        "decay" => BassMessage::DecaySeconds(parameter(key, value, 0.05..=2.0)?),
        "attack" => BassMessage::AttackSeconds(parameter(key, value, 0.0..=0.06)?),
        "accent" => BassMessage::Accent(parameter(key, value, 0.0..=1.0)?),
        "overdrive" => BassMessage::Overdrive(parameter(key, value, 0.0..=1.0)?),
        "muffler" => BassMessage::Muffler(match value {
            "off" => Muffler::Off,
            "1" => Muffler::One,
            "2" => Muffler::Two,
            _ => return Err("muffler must be off, 1 or 2".into()),
        }),
        _ => return Err(format!("unknown tb303 option {key}")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use wavegraph_909::BassDrum;
    use wavegraph_core::{Event, midi::Note};
    use wavegraph_sample::FromSample;
    #[test]
    fn recall_preserves_clip_automation_and_restores_the_new_preset() {
        use wavegraph_303::FactoryPreset;
        let mut voice = Voice::new(
            &Node {
                alias: "bass".into(),
                kind: "tb303".into(),
                options: vec![],
                line: 1,
            },
            44_100,
        )
        .expect("303");
        voice.apply(Message::ClipControl(74, 127));
        voice.apply(Message::ClipControl(18, 64));
        voice.apply(Message::BassPreset(FactoryPreset::DevilDrive, 0));
        let Voice::Bass { synth, .. } = &voice else {
            unreachable!()
        };
        assert_eq!(synth.params.cutoff_hz, 8000.);
        assert_eq!(synth.muffler(), Muffler::One);
        assert_eq!(synth.overdrive(), 28. / 36.);
        voice.apply(Message::EndClip);
        let Voice::Bass { synth, .. } = &voice else {
            unreachable!()
        };
        assert_eq!(synth.params.cutoff_hz, 445.);
        assert_eq!(synth.muffler(), Muffler::Two);
    }

    #[test]
    fn clip_automation_returns_to_the_patch_or_last_live_setting() {
        let mut voice = Voice::new(
            &Node {
                alias: "acid".into(),
                kind: "tb303".into(),
                options: vec![("cutoff".into(), "315".into())],
                line: 1,
            },
            44_100,
        )
        .expect("valid voice");
        let cutoff = |voice: &Voice| match voice {
            Voice::Bass { synth, .. } => synth.params.cutoff_hz,
            _ => unreachable!(),
        };
        voice.apply(Message::ClipControl(74, 127));
        assert_eq!(cutoff(&voice), 8000.);
        voice.apply(Message::EndClip);
        assert_eq!(cutoff(&voice), 315.);
        voice.apply(Message::ClipControl(74, 100));
        voice.apply(Message::Midi(MidiMessage::Control(74, 30)));
        let live = cutoff(&voice);
        voice.apply(Message::ClipControl(74, 110));
        assert_eq!(cutoff(&voice), live);
        voice.apply(Message::Stop);
        assert_eq!(cutoff(&voice), live);
        voice.apply(Message::ClipControl(74, 127));
        assert_eq!(cutoff(&voice), 8000.);
    }

    #[test]
    fn drum_gain_controllers_mute_and_restore_each_ringing_lane() {
        for (kind, pads) in [
            ("tr808", [36, 38, 42, 46, 39, 56]),
            ("tr909", [36, 38, 39, 42, 46, 51]),
        ] {
            let node = Node {
                alias: "kit".into(),
                kind: kind.into(),
                options: vec![],
                line: 1,
            };
            for (cc, number) in DRUM_GAIN_CCS.zip(pads) {
                let mut voice = Voice::new(&node, 44_100).expect("factory kit");
                voice.apply(Message::Midi(MidiMessage::On(Note {
                    number,
                    velocity: 110,
                })));
                for level in [64, 0, 127] {
                    voice.apply(Message::Midi(MidiMessage::Control(cc, level)));
                    let mut mix = [I24::default(); 128];
                    let mut key = mix;
                    voice.render(&mut [&mut mix, &mut key], 0..128);
                    assert_eq!(
                        mix.iter().any(|s| s.inner() != 0),
                        level != 0,
                        "{kind} {number}"
                    );
                    assert_eq!(
                        key.iter().any(|s| s.inner() != 0),
                        level != 0 && number == 36
                    );
                }
            }
        }
    }

    #[test]
    fn each_instrument_starts_at_the_event_frame_and_the_kick_feeds_its_own_bus() {
        for kind in ["tb303", "tr808", "tr909"] {
            let node = Node {
                alias: "voice".into(),
                kind: kind.into(),
                options: vec![],
                line: 1,
            };
            let mut voice = Voice::new(&node, 44_100).expect("valid voice");
            let mut mix = [I24::default(); 128];
            let mut kick = [I24::default(); 128];
            let mut outputs: [&mut [I24]; 2] = [&mut mix, &mut kick];
            let count = voice.outlets().len();
            let note = Note {
                number: 36,
                velocity: 120,
            };
            voice.process(&mut ProcessContext {
                frames: 128,
                inputs: &[],
                outputs: &mut outputs[..count],
                events: &[Event {
                    frame: 31,
                    port: 0,
                    message: Message::Midi(MidiMessage::On(note)),
                }],
                emit: &mut Err,
            });
            assert!(mix[..31].iter().all(|v| v.inner() == 0), "{kind}");
            assert!(mix[31..].iter().any(|v| v.inner() != 0), "{kind}");
            if kind == "tr909" {
                let mut reference =
                    Tr909::with_decay(Samples::X0XPROC1, 44_100, 1, 55).expect("factory kit");
                assert_eq!(kick[..31], [I24::default(); 31]);
                reference.trigger(wavegraph_909::Voice::Kick);
                for (out, key) in mix[31..].iter().zip(&kick[31..]) {
                    let dry = reference.next_voices()[0];
                    assert_eq!(*key, I24::from_sample_(dry));
                    assert_eq!(out.inner(), BassDrum::parallel_drive(dry) << 8);
                }
            } else if kind == "tr808" {
                assert_eq!(mix, kick, "only the kick was struck in {kind}");
            }
        }
    }
}
