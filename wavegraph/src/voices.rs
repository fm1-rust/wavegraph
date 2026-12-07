//! Instrument adapters for the desktop patch's common MIDI inlet and Q23 signal buses.

use core::ops::RangeInclusive;
use wavegraph_303::{Message as BassMessage, Muffler, Tb303, Waveform};
use wavegraph_808::{Controls, Tr808};
use wavegraph_909::{BassDrum, Samples, Tr909};
use wavegraph_compiler::{Node, NodeSpec};
use wavegraph_core::{Port, Process, ProcessContext, midi::MidiMessage};
use wavegraph_sample::{FromSample, I24, types::i24};

use crate::nodes::Message;

pub(crate) fn spec(kind: &str) -> Option<NodeSpec> {
    let outputs: &'static [&'static str] = match kind {
        "tb303" => &["out"],
        "tr808" | "tr909" => &["out", "kick"],
        _ => return None,
    };
    Some(NodeSpec {
        inputs: &[],
        outputs,
    })
}

pub(crate) enum Voice {
    Bass {
        synth: Box<Tb303>,
        slide: bool,
        /// Patch or live switch setting to restore when a clip leaves.
        muffler: Muffler,
        restore: heapless::Vec<(u8, BassMessage), 10>,
        manual: u128,
    },
    Kit808 {
        kit: Tr808,
        controls: Controls,
    },
    Kit909(Tr909<'static>),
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
        let mut voice = match node.kind.as_str() {
            "tb303" => Self::Bass {
                // Reserve headroom before converting resonant peaks to Q23.
                synth: Box::new(
                    Tb303::new(sample_rate as f32)
                        .with_compact_ladder()
                        .with_output_gain(0.125)
                        .with_idle_suspension(),
                ),
                slide: false,
                muffler: Muffler::Off,
                restore: heapless::Vec::new(),
                manual: 0,
            },
            "tr808" => Self::Kit808 {
                kit: Tr808::new(sample_rate, 1).ok_or("invalid TR-808 sample rate")?,
                controls: Controls::INITIAL,
            },
            "tr909" => {
                // These CC0 cymbal recordings are played at one sample per graph frame.
                if sample_rate != 44_100 {
                    return Err("the TR-909 sample bank requires a 44100 Hz graph".into());
                }
                Self::Kit909(
                    Tr909::with_decay(Samples::X0XPROC1, sample_rate, 1, 55)
                        .ok_or("invalid TR-909 sample bank")?,
                )
            }
            kind => return Err(format!("unknown instrument {kind}")),
        };
        for (key, value) in &node.options {
            // The sequencer parses steps on the control thread.
            if key == "steps" {
                continue;
            }
            match &mut voice {
                Self::Bass { synth, muffler, .. } => {
                    let message = match key.as_str() {
                        "wave" => BassMessage::Waveform(match value.as_str() {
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
                        "muffler" => {
                            *muffler = match value.as_str() {
                                "off" => Muffler::Off,
                                "1" => Muffler::One,
                                "2" => Muffler::Two,
                                _ => return Err("muffler must be off, 1 or 2".into()),
                            };
                            BassMessage::Muffler(*muffler)
                        }
                        _ => return Err(format!("unknown tb303 option {key}")),
                    };
                    synth.apply(message);
                }
                Self::Kit808 { kit, controls } => {
                    let field = match key.as_str() {
                        "kick_tone" => &mut controls.kick_tone,
                        "kick_decay" => &mut controls.kick_decay,
                        "snare_tone" => &mut controls.snare_tone,
                        "snappy" => &mut controls.snappy,
                        _ => return Err(format!("unknown tr808 option {key}")),
                    };
                    *field = parameter(key, value, 0..=127)?;
                    kit.send(wavegraph_808::Message::Controls(*controls));
                }
                Self::Kit909(kit) if key == "decay" => {
                    kit.set_decay([parameter(key, value, 0..=100)?; 3]);
                }
                Self::Kit909(_) => return Err(format!("unknown tr909 option {key}")),
            }
        }
        Ok(voice)
    }

    fn apply(&mut self, message: Message) {
        use MidiMessage::{Control, Off, On};
        if let Self::Bass {
            synth,
            muffler,
            restore,
            manual,
            ..
        } = self
        {
            match message {
                Message::ClipControl(cc, _) if *manual & (1_u128 << cc) != 0 => return,
                Message::ClipControl(cc, _) if !restore.iter().any(|(n, _)| *n == cc) => {
                    let p = &synth.params;
                    let setting = match cc {
                        74 => BassMessage::CutoffHz(p.cutoff_hz),
                        71 => BassMessage::Resonance(p.resonance),
                        12 => BassMessage::EnvOctaves(p.env_oct),
                        75 => BassMessage::DecaySeconds(p.decay_s),
                        73 => BassMessage::AttackSeconds(p.attack_s),
                        16 => BassMessage::Accent(p.accent),
                        17 => BassMessage::Overdrive(synth.overdrive()),
                        18 => BassMessage::Muffler(*muffler),
                        104 => BassMessage::TuningSemitones(p.tuning_st),
                        70 => BassMessage::Waveform(p.waveform),
                        _ => return,
                    };
                    restore
                        .push((cc, setting))
                        .expect("one entry per supported knob");
                }
                Message::Midi(Control(cc, value)) if cc < 120 => {
                    // Let the performer ride this knob through the current
                    // clip's repeats. Other automation keeps playing.
                    *manual |= 1_u128 << cc;
                    restore.retain(|(n, _)| *n != cc);
                    if cc == 18 {
                        *muffler = muffler_mode(value);
                    }
                }
                Message::EndClip | Message::Start | Message::Stop => {
                    *manual = 0;
                    while let Some((_, setting)) = restore.pop() {
                        synth.apply(setting);
                    }
                }
                _ => {}
            }
        }
        let midi = match message {
            Message::Midi(midi) => midi,
            Message::ClipControl(cc, value) => Control(cc, value),
            Message::Slide(note) => On(note),
            Message::Tempo(_)
            | Message::EndClip
            | Message::Pause
            | Message::Resume
            | Message::Effect(_) => return,
            Message::Start | Message::Stop => Control(123, 0),
        };
        match self {
            Self::Bass { synth, slide, .. } => {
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
                        let unit = f32::from(value) / 127.0;
                        match cc {
                            74 => BassMessage::CutoffHz(
                                (62.5 * (7.0 * unit).exp2()).round_ties_even(),
                            ),
                            71 => BassMessage::Resonance(unit),
                            12 => BassMessage::EnvOctaves(6.0 * unit),
                            75 => BassMessage::DecaySeconds(0.05 + 1.95 * unit),
                            73 => BassMessage::AttackSeconds(0.060 * unit),
                            16 => BassMessage::Accent(unit),
                            17 => BassMessage::Overdrive(unit),
                            18 => BassMessage::Muffler(muffler_mode(value)),
                            104 => BassMessage::TuningSemitones(
                                (f32::from(value) - 64.0) * 12.0
                                    / if value < 64 { 64.0 } else { 63.0 },
                            ),
                            70 => BassMessage::Waveform(if value < 64 {
                                Waveform::Sawtooth
                            } else {
                                Waveform::Square
                            }),
                            _ => return,
                        }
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
            Self::Kit909(kit) => match midi {
                On(note) => {
                    if let Some(hit) = wavegraph_909::Voice::from_midi_note(note.number) {
                        kit.trigger(hit);
                    }
                }
                Control(120 | 123, _) => kit.stop(),
                Control(75, value) => kit.set_decay(
                    [u8::try_from(u16::from(value) * 100 / 127).expect("seven-bit MIDI"); 3],
                ),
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
            Self::Kit909(kit) => {
                let (mix, kick) = outputs.split_at_mut(1);
                for (out, sidechain) in mix[0][frames.clone()].iter_mut().zip(&mut kick[0][frames])
                {
                    let [dry_kick, drums @ ..] = kit.next_voices();
                    *sidechain = I24::from_sample_(dry_kick);
                    // Keep the other five voices at 3/4 gain and saturate once after summing.
                    let rest: i32 = drums.into_iter().map(i32::from).sum();
                    let kick = BassDrum::parallel_drive(dry_kick) << 8;
                    let mix = kick.saturating_add(rest.saturating_mul(192));
                    *out = I24::new_unchecked(mix.clamp(i24::MIN.inner(), i24::MAX.inner()));
                }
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
            Self::Kit808 { .. } | Self::Kit909(_) => &[Port::Signal; 2],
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
    }
}

fn muffler_mode(value: u8) -> Muffler {
    match value {
        0..=42 => Muffler::Off,
        43..=84 => Muffler::One,
        _ => Muffler::Two,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wavegraph_core::{Event, midi::Note};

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
