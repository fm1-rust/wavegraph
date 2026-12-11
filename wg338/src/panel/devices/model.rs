//! The values displayed by the device panel are also the values sent to the graph.
use wavegraph::{Editor, TrackBinding, rack::*};

pub(super) const TYPES: [(&str, &str); 7] = [
    ("none", "Empty"),
    ("compressor", "Sidechain"),
    ("saturator", "Saturator"),
    ("phaser", "Phaser"),
    ("flanger", "Flanger"),
    ("eq", "3-band EQ"),
    ("chorus", "Chorus"),
];
const KEYS: [Key; 5] = [Key::Program, Key::External, Key::Key2, Key::Key3, Key::Key4];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Unit {
    Raw,
    Gain,
    Db,
    Ratio,
    Hz,
    Ms,
    Percent,
    Beats,
    Volume,
    Choices(&'static [&'static str]),
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Field {
    pub name: &'static str,
    pub value: i16,
    pub min: i16,
    pub max: i16,
    pub unit: Unit,
}

impl Field {
    pub fn readout(self) -> String {
        let n = self.value;
        match self.unit {
            Unit::Raw => n.to_string(),
            Unit::Gain => format!("{}%", (n * 100 + 64) / 128),
            Unit::Volume if n == 0 => "−∞ dB".into(),
            Unit::Volume => format!("{:.1} dB", 20. * (f32::from(n) / 128.).log10()),
            Unit::Db => format!("{n:+} dB"),
            Unit::Ratio if n % 2 == 0 => format!("{}:1", n / 2),
            Unit::Ratio => format!("{}.5:1", n / 2),
            Unit::Hz => format!("{n} Hz"),
            Unit::Ms => format!("{n} ms"),
            Unit::Percent => format!("{n}%"),
            Unit::Beats => BeatDivision::from_index(n as u8)
                .expect("bounded beat detent")
                .label()
                .into(),
            Unit::Choices(labels) => labels[n as usize].into(),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Device {
    Verb {
        decay: u8,
        wet: u8,
        on: bool,
    },
    Delay {
        wet: u8,
        feedback: u8,
        on: bool,
        beat: bool,
        beats: BeatDivision,
        ms: u16,
    },
    Eq(EqControls),
    Dynamics(Dynamics, bool),
    Output(u8),
    Level {
        gain: u8,
        on: bool,
    },
    Slot(Insert),
    Sends([u8; 2]),
    Clock(BeatDivision),
    Flanger(FlangerControls),
    Filter(PatternFilterControls),
    Slicer(SlicerControls),
}

impl Device {
    pub fn enabled(&mut self) -> Option<&mut bool> {
        Some(match self {
            Self::Verb { on, .. }
            | Self::Delay { on, .. }
            | Self::Dynamics(_, on)
            | Self::Level { on, .. } => on,
            Self::Slot(Insert::Saturator(c)) => &mut c.enabled,
            Self::Slot(Insert::Compressor { enabled, .. }) => enabled,
            Self::Flanger(c) | Self::Slot(Insert::Flanger(c) | Insert::Phaser(c)) => &mut c.enabled,
            Self::Slot(Insert::Chorus(c)) => &mut c.enabled,
            Self::Eq(c) | Self::Slot(Insert::Eq(c)) => &mut c.enabled,
            Self::Filter(c) => &mut c.enabled,
            Self::Slicer(c) => &mut c.enabled,
            _ => return None,
        })
    }

    // One declaration supplies the unit, range, readout and write target for each control.
    pub fn fields(&mut self, mut visit: impl FnMut(Field) -> i16) {
        use Unit::{Db, Gain, Hz, Ms, Percent, Raw};
        struct Fields<F>(F);
        impl<F: FnMut(Field) -> i16> Fields<F> {
            fn value<T: Into<i32> + TryFrom<i16> + Copy>(
                &mut self,
                name: &'static str,
                v: &mut T,
                min: i16,
                max: i16,
                unit: Unit,
            ) {
                let n = (*v).into() as i16;
                let next = (self.0)(Field {
                    name,
                    value: n,
                    min,
                    max,
                    unit,
                })
                .clamp(min, max);
                if let Ok(value) = T::try_from(next) {
                    *v = value;
                }
            }
            fn beats(&mut self, v: &mut BeatDivision) {
                let mut i = v.index();
                self.value(
                    "Beats",
                    &mut i,
                    0,
                    i16::from(BeatDivision::MAX_INDEX),
                    Unit::Beats,
                );
                *v = BeatDivision::from_index(i).expect("bounded beat detent");
            }
        }
        let mut p = Fields(&mut visit);
        let is_beat_flanger = matches!(self, Self::Flanger(_));
        match self {
            Self::Verb { decay, wet, .. } => {
                p.value("Decay", decay, 0, 127, Raw);
                p.value("Return", wet, 0, 128, Gain);
            }
            Self::Delay {
                beat,
                beats,
                ms,
                feedback,
                wet,
                ..
            } => {
                if *beat {
                    p.beats(beats);
                } else {
                    p.value("Time", ms, 1, 2000, Ms);
                }
                p.value("Feedback", feedback, 0, 95, Percent);
                p.value("Return", wet, 0, 128, Gain);
            }
            Self::Eq(c) | Self::Slot(Insert::Eq(c)) => {
                for (v, name) in c.db.iter_mut().zip(["Low", "Mid", "High"]) {
                    p.value(name, v, -12, 12, Db);
                }
            }
            Self::Dynamics(c, _) => {
                p.value("Threshold", &mut c.threshold_db, -36, 0, Db);
                p.value("Ratio", &mut c.ratio_x2, 2, 16, Unit::Ratio);
                p.value("Makeup", &mut c.makeup_db, 0, 12, Db);
                p.value("Ceiling", &mut c.ceiling_db, -12, 0, Db);
            }
            Self::Output(v) => p.value("Level", v, 0, 128, Unit::Volume),
            Self::Level { gain, .. } => p.value("Volume", gain, 0, 255, Unit::Volume),
            Self::Sends([reverb, delay]) => {
                p.value("Reverb", reverb, 0, 128, Gain);
                p.value("Delay", delay, 0, 128, Gain);
            }
            Self::Slot(Insert::None) => {}
            Self::Slot(Insert::Saturator(c)) => {
                p.value("Drive", &mut c.drive, 0, 128, Gain);
                p.value("Mix", &mut c.mix, 0, 128, Gain);
                p.value("Level", &mut c.level, 0, 128, Gain);
                p.value("Shape", &mut c.shape, 0, 128, Gain);
            }
            Self::Slot(Insert::Compressor {
                key,
                depth,
                split_hz,
                ..
            }) => {
                let mut source = *key as i16;
                p.value(
                    "Key",
                    &mut source,
                    0,
                    4,
                    Unit::Choices(&["Self", "909 kick", "909 kit", "808 kick", "808 kit"]),
                );
                *key = KEYS[source as usize];
                p.value("Depth", depth, 0, 100, Percent);
                p.value("Crossover", split_hz, 40, 1000, Hz);
            }
            Self::Slot(Insert::Phaser(c) | Insert::Flanger(c)) | Self::Flanger(c) => {
                // The Beat FX flanger takes its rate from the channel beat clock.
                if !is_beat_flanger {
                    p.value("Rate", &mut c.rate, 0, 128, Raw);
                }
                p.value("Depth", &mut c.depth, 0, 128, Gain);
                p.value("Feedback", &mut c.feedback, 0, 128, Raw);
                p.value("Mix", &mut c.mix, 0, 128, Gain);
            }
            Self::Slot(Insert::Chorus(c)) => {
                p.value("Rate", &mut c.rate, 0, 127, Raw);
                p.value("Depth", &mut c.depth, 0, 128, Gain);
                p.value("Tone", &mut c.tone, 0, 128, Gain);
                p.value("Mix", &mut c.mix, 0, 100, Percent);
            }
            Self::Clock(beats) => p.beats(beats),
            Self::Filter(c) => {
                let mut mode = i16::from(c.mode == FilterMode::BandPass);
                p.value(
                    "Mode",
                    &mut mode,
                    0,
                    1,
                    Unit::Choices(&["Low-pass", "Band-pass"]),
                );
                c.mode = if mode == 0 {
                    FilterMode::LowPass
                } else {
                    FilterMode::BandPass
                };
                p.value("Cutoff", &mut c.cutoff_hz, 40, 8000, Hz);
                p.value("Resonance", &mut c.resonance, 0, 128, Gain);
                p.value("Amount", &mut c.amount, 0, 128, Gain);
                p.value("Decay", &mut c.decay_ms, 10, 2000, Ms);
            }
            Self::Slicer(c) => p.value("Depth", &mut c.depth, 0, 128, Gain),
        }
    }

    pub fn edit(self, group: Group, field: Option<usize>, rack: &Rack) -> Edit {
        match self {
            Self::Verb { decay, wet, on } => match field {
                Some(0) => Edit::Decay(decay),
                Some(1) => Edit::Return(wet),
                _ => Edit::ReturnOn(on),
            },
            Self::Delay {
                wet,
                feedback,
                on,
                beat,
                beats,
                ms,
            } => match field {
                Some(0) => Edit::Time(if beat {
                    DelayTime::Beats(beats)
                } else {
                    DelayTime::Milliseconds(ms)
                }),
                Some(1) => Edit::Feedback(feedback),
                Some(2) => Edit::Return(wet),
                _ => Edit::ReturnOn(on),
            },
            Self::Eq(c) => Edit::Eq(c.db, c.enabled),
            Self::Dynamics(c, on) => Edit::Dynamics(c, on),
            Self::Output(v) => Edit::Output(v),
            Self::Level { gain, on } => {
                let Group::Level(t) = group else {
                    unreachable!()
                };
                if field.is_some() {
                    Edit::Level(rack.bindings[t].input, gain)
                } else {
                    Edit::ChannelOn(rack.bindings[t].input, on)
                }
            }
            Self::Slot(c) => {
                let Group::Insert(_, slot) = group else {
                    unreachable!()
                };
                Edit::Insert([Slot::First, Slot::Second][slot], c)
            }
            Self::Sends(levels) => {
                let index = field.expect("send control");
                let Group::Sends(track) = group else {
                    unreachable!()
                };
                Edit::Send {
                    track: rack.bindings[track].input,
                    delay: index == 1,
                    level: levels[index],
                }
            }
            Self::Clock(beats) => Edit::Beats(beats),
            Self::Flanger(c) => Edit::Flanger(c),
            Self::Filter(c) => Edit::Filter(c),
            Self::Slicer(c) => Edit::Slicer(c),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::panel) enum Group {
    Level(usize),
    Master(usize),
    Sends(usize),
    Insert(usize, usize),
    Beat(usize, usize),
    Clock(usize),
}

impl Group {
    pub(super) fn node(self, rack: &Rack) -> Option<u8> {
        match self {
            Self::Master(i) => rack.master_nodes[i.min(2)],
            Self::Sends(t) | Self::Level(t) => Some(rack.bindings[t].mixer),
            Self::Insert(t, _) | Self::Beat(t, _) | Self::Clock(t) => Some(rack.bindings[t].strip),
        }
    }
}

pub(super) struct Channel {
    pub level: Device,
    pub slots: [Device; 2],
    pub sends: Device,
    pub clock: Device,
    pub beat: [Device; 3],
    pub echo: StepPattern,
    pub echo_open: bool,
    pub slice: StepPattern,
    pub filter: [u8; 16],
    pub preset: Option<usize>,
}
pub(super) struct Rack {
    pub bindings: [TrackBinding; 4],
    master_nodes: [Option<u8>; 3],
    pub master: [Device; 5],
    pub channels: [Channel; 4],
}

impl Rack {
    pub fn new(editor: &Editor, bindings: [TrackBinding; 4]) -> Self {
        let channels = bindings.map(|binding| {
            let Some(EffectSettings::Strip(strip)) = editor.initial_effect(binding.strip) else {
                unreachable!("validated track strip");
            };
            let Some(EffectSettings::Mixer(mixer)) = editor.initial_effect(binding.mixer) else {
                unreachable!("validated track mixer");
            };
            let input = usize::from(binding.input);
            Channel {
                level: Device::Level {
                    gain: mixer.levels[input],
                    on: true,
                },
                slots: strip.slots.map(Device::Slot),
                sends: Device::Sends([mixer.reverb[input], mixer.delay[input]]),
                clock: Device::Clock(strip.beats),
                beat: [
                    Device::Flanger(strip.flanger),
                    Device::Filter(strip.filter),
                    Device::Slicer(strip.slicer),
                ],
                echo: mixer.patterns[input],
                echo_open: mixer.echo_open,
                slice: strip.slice_pattern,
                filter: strip.filter_pattern,
                preset: None,
            }
        });
        // Prefer the named rack unit. A patch can rename it when its role is unambiguous.
        let graph = editor.control().graph();
        let master_nodes =
            [("verb", "reverb"), ("echo", "delay"), ("master", "master")].map(|(alias, kind)| {
                if let Some(node) = graph.node(alias).filter(|n| n.kind == kind) {
                    return Some(node.id);
                }
                let mut matches = graph.nodes.iter().filter(|n| n.kind == kind);
                let node = matches.next()?;
                matches.next().is_none().then_some(node.id)
            });
        let [verb, echo, master] =
            master_nodes.map(|node| node.and_then(|id| editor.initial_effect(id)));
        let verb = match verb {
            Some(EffectSettings::Reverb(settings)) => settings,
            _ => ReverbSettings::default(),
        };
        let echo = match echo {
            Some(EffectSettings::Delay(settings)) => settings,
            _ => DelaySettings::default(),
        };
        let master = match master {
            Some(EffectSettings::Master(settings)) => settings,
            _ => MasterSettings::default(),
        };
        // Retain a value for the inactive time control when the user switches modes.
        let (beat, beats, ms) = match echo.time {
            DelayTime::Beats(beats) => (true, beats, 369),
            DelayTime::Milliseconds(ms) => (false, BeatDivision::DOTTED_EIGHTH, ms),
        };
        Self {
            bindings,
            master_nodes,
            channels,
            master: [
                Device::Verb {
                    decay: verb.decay,
                    wet: verb.wet,
                    on: verb.enabled,
                },
                Device::Delay {
                    wet: echo.wet,
                    feedback: echo.feedback,
                    on: echo.enabled,
                    beat,
                    beats,
                    ms,
                },
                Device::Eq(master.eq),
                Device::Dynamics(master.dynamics, master.dynamics_enabled),
                Device::Output(master.volume),
            ],
        }
    }

    pub fn device(&mut self, group: Group) -> &mut Device {
        match group {
            Group::Master(i) => &mut self.master[i],
            Group::Level(t) => &mut self.channels[t].level,
            Group::Sends(t) => &mut self.channels[t].sends,
            Group::Insert(t, s) => &mut self.channels[t].slots[s],
            Group::Beat(t, b) => &mut self.channels[t].beat[b],
            Group::Clock(t) => &mut self.channels[t].clock,
        }
    }
}
