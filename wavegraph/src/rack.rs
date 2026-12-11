//! Live controls for the desktop rack. Values use the same units as the DSP.

pub use crate::effects::settings::{
    DelaySettings, EffectSettings, MasterSettings, MixerSettings, ReverbSettings, StripSettings,
};

/// Per-voice gain controllers in the addressed drum kit's dry-outlet order.
/// Zero mutes, 64 is unity and 127 gives just under 6 dB of boost.
pub use wavegraph_instrument::DRUM_GAIN_CCS;

pub use wavegraph_fx::{
    BeatDivision, ChorusControls, Dynamics, EqControls, FILTER_PATTERNS, FilterMode,
    FlangerControls, PatternFilterControls, PhaserControls, SaturatorControls, SlicerControls,
    StepPattern,
};

/// One of the two serial channel inserts, in signal order.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Slot {
    /// Before slot two.
    First,
    /// After slot one and before the Beat FX.
    Second,
}

/// Signal used by the compressor's detector.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Key {
    /// The signal entering this insert.
    Program,
    /// The strip's wired `key` input.
    External,
    /// Second external detector input on a `strip4` node.
    Key2,
    /// Third external detector input.
    Key3,
    /// Fourth external detector input.
    Key4,
}

/// A complete insert setting. Editing a parameter retains the running processor's history.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Insert {
    /// Empty slot.
    None,
    /// Cubic to hard-knee waveshaper.
    Saturator(SaturatorControls),
    /// Low-band sidechain compressor.
    Compressor {
        /// Detector source.
        key: Key,
        /// Amount of ducking, 0–100 percent.
        depth: u8,
        /// Low-band crossover in Hz.
        split_hz: u16,
        /// Enable processing.
        enabled: bool,
    },
    /// Swept all-pass filter.
    Phaser(PhaserControls),
    /// Short modulated delay.
    Flanger(FlangerControls),
    /// Dual-tap chorus.
    Chorus(ChorusControls),
    /// Three-band equalizer.
    Eq(EqControls),
}

impl Insert {
    /// Both channel inserts for a factory 303 preset with a wired kick detector.
    #[must_use]
    pub fn bass_preset(preset: wavegraph_303::FactoryPreset) -> [Self; 2] {
        use wavegraph_303::presets::rack::SecondInsert;
        let rack = preset.rack();
        [
            Self::Saturator(rack.saturator),
            match rack.second_insert {
                SecondInsert::None => Self::None,
                SecondInsert::KickSidechain { depth, split_hz } => Self::Compressor {
                    key: Key::External,
                    depth,
                    split_hz,
                    enabled: true,
                },
                SecondInsert::Phaser(p) => Self::Phaser(p),
            },
        ]
    }

    /// Factory settings for a strip constructor's `slot1` or `slot2` option.
    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        Some(match name {
            "none" => Self::None,
            "saturator" => Self::Saturator(SaturatorControls {
                drive: 80,
                mix: 96,
                level: 28,
                ..SaturatorControls::INITIAL
            }),
            "compressor" => Self::Compressor {
                key: Key::External,
                depth: 75,
                split_hz: 180,
                enabled: true,
            },
            "phaser" => Self::Phaser(PhaserControls::INITIAL),
            "flanger" => Self::Flanger(FlangerControls::INITIAL),
            "chorus" => Self::Chorus(ChorusControls::INITIAL),
            "eq" => Self::Eq(EqControls::INITIAL),
            _ => return None,
        })
    }
}

/// Echo spacing, independent of whether the wet return is audible.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DelayTime {
    /// Fixed milliseconds, 1–2000.
    Milliseconds(u16),
    /// Follow the current transport tempo.
    Beats(BeatDivision),
}

/// An ordered live edit for one native effect node.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Edit {
    /// Replace or edit one serial insert.
    Insert(Slot, Insert),
    /// Beat-synced flanger controls.
    Flanger(FlangerControls),
    /// Pattern filter controls.
    Filter(PatternFilterControls),
    /// Sixteen filter trigger velocities. Zero is a rest.
    FilterPattern([u8; 16]),
    /// Slicer depth and bypass.
    Slicer(SlicerControls),
    /// Sixteen slicer gates.
    SlicePattern(StepPattern),
    /// Spacing of the channel Beat FX.
    Beats(BeatDivision),
    /// Gate one track's post-fader delay send on these sixteenths.
    EchoPattern(u8, StepPattern),
    /// Open or close the shared echo input without muting the return.
    EchoInput(bool),
    /// Post-insert channel fader, 0–255 in units of 1/128.
    Level(u8, u8),
    /// Mute or restore a channel's dry path and both sends, retaining its fader.
    ChannelOn(u8, bool),
    /// Post-fader reverb or delay send (0–128) for one mixer input.
    Send {
        /// Zero-based mixer input.
        track: u8,
        /// Select delay, or reverb when false.
        delay: bool,
        /// Send gain.
        level: u8,
    },
    /// Reverb decay.
    Decay(u8),
    /// Wet-only return gain, 0–128.
    Return(u8),
    /// Enable a wet return.
    ReturnOn(bool),
    /// Delay feedback in percent.
    Feedback(u8),
    /// Fixed or tempo-synchronized delay.
    Time(DelayTime),
    /// Master EQ gains in whole dB and bypass state.
    Eq([i8; 3], bool),
    /// Master compressor and final limiter.
    Dynamics(Dynamics, bool),
    /// Post-limiter stereo fader, 0–128 (unity).
    Output(u8),
}

impl Edit {
    pub(crate) fn accepts(self, kind: &str) -> bool {
        match self {
            Self::Insert(
                _,
                Insert::Compressor {
                    key: Key::Key2 | Key::Key3 | Key::Key4,
                    ..
                },
            ) => kind == "strip4",
            Self::Insert(..)
            | Self::Flanger(_)
            | Self::Filter(_)
            | Self::FilterPattern(_)
            | Self::Slicer(_)
            | Self::SlicePattern(_)
            | Self::Beats(_) => matches!(kind, "strip" | "strip4"),
            Self::EchoPattern(t, _)
            | Self::Send { track: t, .. }
            | Self::Level(t, _)
            | Self::ChannelOn(t, _) => kind == "mixer4" && t < 4,
            Self::EchoInput(_) => kind == "mixer4",
            Self::Decay(_) => kind == "reverb",
            Self::Return(_) | Self::ReturnOn(_) => matches!(kind, "reverb" | "delay"),
            Self::Feedback(_) | Self::Time(_) => kind == "delay",
            Self::Eq(..) | Self::Dynamics(..) | Self::Output(_) => kind == "master",
        }
    }
}
