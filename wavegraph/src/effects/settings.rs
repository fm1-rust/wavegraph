//! Decode a WGL effect node into the values used to build its processor and controls.
use super::Options;
use crate::rack::{DelayTime, Insert};
use wavegraph_compiler::Node;
use wavegraph_fx::{
    BeatDivision, Dynamics, EqControls, FlangerControls, PatternFilterControls, SlicerControls,
    StepPattern,
};

/// Construction settings for an effect node, before live edits or MIDI events.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EffectSettings {
    /// Two serial inserts and three beat effects.
    Strip(StripSettings),
    /// Four input faders and their post-fader sends.
    Mixer(MixerSettings),
    /// Wet-only reverb return.
    Reverb(ReverbSettings),
    /// Wet-only delay return.
    Delay(DelaySettings),
    /// Stereo output and master processing.
    Master(MasterSettings),
}

/// Construction settings for a `strip` or `strip4` node.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StripSettings {
    /// Whether the graph supplies four external detector signals.
    pub multi_key: bool,
    /// The two inserts in signal order.
    pub slots: [Insert; 2],
    /// Beat division shared by the clocked effects.
    pub beats: BeatDivision,
    /// Beat-synchronized flanger.
    pub flanger: FlangerControls,
    /// Rhythmically triggered filter.
    pub filter: PatternFilterControls,
    /// One trigger velocity per sixteenth.
    pub filter_pattern: [u8; 16],
    /// Beat-synchronized slicer.
    pub slicer: SlicerControls,
    /// Sixteen slicer gates.
    pub slice_pattern: StepPattern,
}

/// Construction settings for a `mixer4` node, in input port order.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MixerSettings {
    /// Fader levels in units of 1/128.
    pub levels: [u8; 4],
    /// Reverb send gains in units of 1/128.
    pub reverb: [u8; 4],
    /// Delay send gains in units of 1/128.
    pub delay: [u8; 4],
    /// Sixteen echo send gates per input.
    pub patterns: [StepPattern; 4],
    /// Shared echo send input is open.
    pub echo_open: bool,
    /// Bits of dry output headroom.
    pub headroom: u8,
}

/// Construction settings for a `reverb` return.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ReverbSettings {
    /// Return gain, 0..=128.
    pub wet: u8,
    /// Tail decay, 0..=127.
    pub decay: u8,
    /// Whether the return is audible.
    pub enabled: bool,
}

impl Default for ReverbSettings {
    fn default() -> Self {
        Self {
            wet: 104,
            decay: 90,
            enabled: true,
        }
    }
}

/// Construction settings for a `delay` return.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DelaySettings {
    /// Repeat interval.
    pub time: DelayTime,
    /// Return gain, 0..=128.
    pub wet: u8,
    /// Feedback percentage.
    pub feedback: u8,
    /// Whether the return is audible.
    pub enabled: bool,
}

impl Default for DelaySettings {
    fn default() -> Self {
        Self {
            time: DelayTime::Beats(BeatDivision::DOTTED_EIGHTH),
            wet: 76,
            feedback: 43,
            enabled: true,
        }
    }
}

/// Construction settings for a stereo `master` output.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MasterSettings {
    /// EQ bands and bypass.
    pub eq: EqControls,
    /// Compressor and limiter controls.
    pub dynamics: Dynamics,
    /// Whether the dynamics section is processing.
    pub dynamics_enabled: bool,
    /// Stereo fader in units of 1/128.
    pub volume: u8,
    /// Bits restored to the dry input before mixing.
    pub headroom: u8,
    /// Reverb and delay pan positions, from -64 (left) to 64 (right).
    pub pan: [i8; 2],
}

impl Default for MasterSettings {
    fn default() -> Self {
        Self {
            eq: EqControls::INITIAL,
            dynamics: Dynamics::GLUE,
            dynamics_enabled: true,
            volume: 128,
            headroom: 0,
            pan: [0; 2],
        }
    }
}

impl EffectSettings {
    pub(crate) fn from_node(node: &Node) -> Result<Self, String> {
        let mut o = Options(
            node.options
                .iter()
                .map(|(k, v)| (k.as_str(), v.as_str()))
                .collect(),
        );
        let settings = match node.kind.as_str() {
            "strip" | "strip4" => {
                let mut slot = |key| {
                    let name = o.take(key).unwrap_or("none");
                    Insert::named(name).ok_or_else(|| format!("unknown strip insert {name}"))
                };
                let slots = [slot("slot1")?, slot("slot2")?];
                let pattern = o.pattern("filter-pattern", StepPattern::from_bits(0x1111))?;
                Self::Strip(StripSettings {
                    multi_key: node.kind == "strip4",
                    slots,
                    beats: o.division()?,
                    flanger: FlangerControls {
                        enabled: o.switch("flanger", false)?,
                        ..FlangerControls::INITIAL
                    },
                    filter: PatternFilterControls {
                        enabled: o.switch("filter", false)?,
                        ..PatternFilterControls::INITIAL
                    },
                    filter_pattern: core::array::from_fn(|i| {
                        if pattern.active(u8::try_from(i).expect("sixteen steps")) {
                            127
                        } else {
                            0
                        }
                    }),
                    slicer: SlicerControls {
                        enabled: o.switch("slicer", false)?,
                        ..SlicerControls::INITIAL
                    },
                    slice_pattern: o.pattern("slice-pattern", StepPattern::FIRST_HALF)?,
                })
            }
            "mixer4" => {
                let mut gains = |name, default, max| {
                    let mut values = [default; 4];
                    if let Some(text) = o.take(name) {
                        let mut fields = text.split(',');
                        for (port, value) in values.iter_mut().enumerate() {
                            *value = fields
                                .next()
                                .and_then(|s| s.parse::<u8>().ok())
                                .filter(|v| *v <= max)
                                .ok_or_else(|| {
                                    format!(
                                        "invalid {name} list at track {}",
                                        port.saturating_add(1)
                                    )
                                })?;
                        }
                        if fields.next().is_some() {
                            return Err(format!("{name} needs exactly four gains"));
                        }
                    }
                    Ok(values)
                };
                let levels = gains("levels", 128, u8::MAX)?;
                let reverb = gains("reverb", 0, 128)?;
                let delay = gains("delay", 0, 128)?;
                let mut patterns = [StepPattern::ALL; 4];
                for (pattern, key) in patterns
                    .iter_mut()
                    .zip(["echo1", "echo2", "echo3", "echo4"])
                {
                    *pattern = o.pattern(key, StepPattern::ALL)?;
                }
                Self::Mixer(MixerSettings {
                    levels,
                    reverb,
                    delay,
                    patterns,
                    headroom: o.number("headroom", 0, 0, 3)?,
                    echo_open: o.switch("echo", true)?,
                })
            }
            "reverb" => {
                let d = ReverbSettings::default();
                Self::Reverb(ReverbSettings {
                    wet: o.number("wet", d.wet, 0, 128)?,
                    decay: o.number("decay", d.decay, 0, 127)?,
                    enabled: o.switch("enabled", d.enabled)?,
                })
            }
            "delay" => {
                let d = DelaySettings::default();
                let time = if o.0.iter().any(|(k, _)| *k == "time-ms") {
                    DelayTime::Milliseconds(o.number("time-ms", 369, 1, 2000)?)
                } else {
                    DelayTime::Beats(o.division()?)
                };
                Self::Delay(DelaySettings {
                    time,
                    wet: o.number("wet", d.wet, 0, 128)?,
                    feedback: o.number("feedback", d.feedback, 0, 95)?,
                    enabled: o.switch("enabled", d.enabled)?,
                })
            }
            "master" => {
                let d = MasterSettings::default();
                Self::Master(MasterSettings {
                    eq: EqControls {
                        db: [
                            o.number("low", d.eq.db[0], -12, 12)?,
                            o.number("mid", d.eq.db[1], -12, 12)?,
                            o.number("high", d.eq.db[2], -12, 12)?,
                        ],
                        enabled: o.switch("eq", d.eq.enabled)?,
                    },
                    dynamics_enabled: o.switch("dynamics", d.dynamics_enabled)?,
                    dynamics: Dynamics {
                        makeup_db: o.number("makeup", d.dynamics.makeup_db, 0, 12)?,
                        threshold_db: o.number("threshold", d.dynamics.threshold_db, -36, 0)?,
                        ratio_x2: o.number("ratio-x2", d.dynamics.ratio_x2, 2, 16)?,
                        ceiling_db: o.number("ceiling", d.dynamics.ceiling_db, -12, 0)?,
                    },
                    volume: o.number("volume", d.volume, 0, 128)?,
                    headroom: o.number("headroom", d.headroom, 0, 3)?,
                    pan: [
                        o.number("reverb-pan", d.pan[0], -64, 64)?,
                        o.number("delay-pan", d.pan[1], -64, 64)?,
                    ],
                })
            }
            _ => return Err(format!("invalid effect {}", node.kind)),
        };
        if let Some((key, _)) = o.0.first() {
            return Err(format!("unknown {} option {key}", node.kind));
        }
        Ok(settings)
    }
}
