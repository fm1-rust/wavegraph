//! Editable 303 voice controls and their ownership during a performance.

use crate::{FactoryPreset, Message, Muffler, Tb303, VoiceParams, Waveform};
use wavegraph_core::parameter::{ManualPolicy, ParameterOwner, ParameterOwnership};

/// The same sweep is used for incoming MIDI, dial gestures, and readback.
pub(crate) struct LinearRange {
    start: f32,
    span: f32,
}

pub(crate) const ENV_OCTAVES: LinearRange = LinearRange {
    start: 0.0,
    span: 6.0,
};
pub(crate) const DECAY_SECONDS: LinearRange = LinearRange {
    start: 0.05,
    span: 1.95,
};

impl LinearRange {
    pub(crate) fn value(&self, unit: f32) -> f32 {
        self.start + self.span * unit
    }

    pub(crate) fn unit(&self, value: f32) -> f32 {
        (value - self.start) / self.span
    }
}

/// An editable 303 program parameter. Notes, slide gates and modulation offsets
/// are performance events delivered directly to the voice.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Parameter {
    /// Filter cutoff.
    Cutoff,
    /// Filter resonance.
    Resonance,
    /// Filter envelope depth.
    EnvMod,
    /// Filter envelope decay.
    Decay,
    /// Oscillator tuning.
    Tuning,
    /// VCA attack.
    Attack,
    /// Accent amount.
    Accent,
    /// Post-VCA drive.
    Overdrive,
    /// Oscillator shape.
    Waveform,
    /// Bass-preserving clipper position.
    Muffler,
}

impl Parameter {
    /// The controls stored in an editable program.
    pub const ALL: [Self; 10] = [
        Self::Cutoff,
        Self::Resonance,
        Self::EnvMod,
        Self::Decay,
        Self::Tuning,
        Self::Attack,
        Self::Accent,
        Self::Overdrive,
        Self::Waveform,
        Self::Muffler,
    ];

    /// Filter cutoff in whole Hz for each position of a seven-bit controller.
    pub const MIDI_CUTOFF: [u16; 128] = [
        62, 65, 67, 70, 73, 76, 79, 82, 85, 88, 92, 95, 99, 103, 107, 111, 115, 120, 124, 129, 134,
        139, 145, 150, 156, 162, 169, 175, 182, 189, 197, 204, 212, 221, 229, 238, 247, 257, 267,
        277, 288, 299, 311, 323, 336, 349, 362, 376, 391, 406, 422, 439, 456, 473, 492, 511, 531,
        552, 573, 595, 619, 643, 668, 694, 721, 749, 778, 808, 840, 872, 906, 942, 978, 1017, 1056,
        1097, 1140, 1184, 1230, 1278, 1328, 1380, 1434, 1489, 1547, 1608, 1670, 1735, 1803, 1873,
        1946, 2022, 2101, 2183, 2267, 2356, 2448, 2543, 2642, 2745, 2852, 2963, 3078, 3198, 3323,
        3452, 3586, 3726, 3871, 4022, 4179, 4341, 4510, 4686, 4868, 5058, 5255, 5460, 5672, 5893,
        6123, 6361, 6609, 6866, 7134, 7411, 7700, 8000,
    ];

    /// WaveGraph's MIDI controller number. Hardware adapters can map these
    /// semantic parameters differently (the TB-03 uses CC18 for delay).
    #[must_use]
    pub const fn cc(self) -> u8 {
        match self {
            Self::Cutoff => 74,
            Self::Resonance => 71,
            Self::EnvMod => 12,
            Self::Decay => 75,
            Self::Tuning => 104,
            Self::Attack => 73,
            Self::Accent => 16,
            Self::Overdrive => 17,
            Self::Waveform => 70,
            Self::Muffler => 18,
        }
    }

    /// Look up a parameter using WaveGraph's MIDI mapping.
    #[must_use]
    pub fn from_cc(cc: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|parameter| parameter.cc() == cc)
    }

    /// Parameter addressed by a valid editable control message. Returns
    /// `None` for out-of-range values, calibration, modulation and note events.
    #[must_use]
    pub fn from_message(message: Message) -> Option<Self> {
        if !message.is_valid() {
            return None;
        }
        Some(match message {
            Message::CutoffHz(_) => Self::Cutoff,
            Message::Resonance(_) => Self::Resonance,
            Message::EnvOctaves(_) => Self::EnvMod,
            Message::DecaySeconds(_) => Self::Decay,
            Message::TuningSemitones(_) => Self::Tuning,
            Message::AttackSeconds(_) => Self::Attack,
            Message::Accent(_) => Self::Accent,
            Message::Overdrive(_) => Self::Overdrive,
            Message::Waveform(_) => Self::Waveform,
            Message::Muffler(_) => Self::Muffler,
            _ => return None,
        })
    }

    /// Convert a controller position into native voice units. Values above the
    /// seven-bit MIDI range select the last position.
    #[must_use]
    pub fn message(self, value: u8) -> Message {
        let value = value.min(127);
        let unit = f32::from(value) / 127.0;
        match self {
            Self::Cutoff => Message::CutoffHz(f32::from(Self::MIDI_CUTOFF[usize::from(value)])),
            Self::Resonance => Message::Resonance(unit),
            Self::EnvMod => Message::EnvOctaves(ENV_OCTAVES.value(unit)),
            Self::Decay => Message::DecaySeconds(DECAY_SECONDS.value(unit)),
            Self::Tuning => Message::TuningSemitones(
                (f32::from(value) - 64.0) * 12.0 / if value < 64 { 64.0 } else { 63.0 },
            ),
            Self::Attack => Message::AttackSeconds(0.060 * unit),
            Self::Accent => Message::Accent(unit),
            Self::Overdrive => Message::Overdrive(unit),
            Self::Waveform => Message::Waveform(if value < 64 {
                Waveform::Sawtooth
            } else {
                Waveform::Square
            }),
            Self::Muffler => Message::Muffler(match value {
                0..=42 => Muffler::Off,
                43..=84 => Muffler::One,
                _ => Muffler::Two,
            }),
        }
    }
}

/// Editable instrument settings in native voice units. These values retain
/// the precision of patch options and factory sounds across clip changes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Program {
    /// Oscillator shape.
    pub waveform: Waveform,
    /// Bass-preserving clipper position.
    pub muffler: Muffler,
    /// Filter cutoff in Hz.
    pub cutoff_hz: f32,
    /// Resonance in 0..=1.
    pub resonance: f32,
    /// Filter envelope depth in octaves.
    pub env_octaves: f32,
    /// Unaccented filter envelope decay in seconds.
    pub decay_seconds: f32,
    /// VCA attack in seconds.
    pub attack_seconds: f32,
    /// Accent in 0..=1.
    pub accent: f32,
    /// Post-VCA overdrive in 0..=1.
    pub overdrive: f32,
    /// Oscillator tuning offset in semitones.
    pub tuning_semitones: f32,
}

impl Program {
    /// Whether the voice accepts every editable control in this program.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        Parameter::ALL
            .into_iter()
            .all(|p| self.message(p).is_valid())
    }

    fn from_voice(params: &VoiceParams, muffler: Muffler, overdrive: f32) -> Self {
        Self {
            waveform: params.waveform,
            muffler,
            cutoff_hz: params.cutoff_hz,
            resonance: params.resonance,
            env_octaves: params.env_oct,
            decay_seconds: params.decay_s,
            attack_seconds: params.attack_s,
            accent: params.accent,
            overdrive,
            tuning_semitones: params.tuning_st,
        }
    }

    /// Copy the oscillator, filter and envelope controls into a voice
    /// calibration, preserving its circuit settings.
    pub fn apply_to_voice(&self, params: &mut VoiceParams) {
        params.waveform = self.waveform;
        params.cutoff_hz = self.cutoff_hz;
        params.resonance = self.resonance;
        params.env_oct = self.env_octaves;
        params.decay_s = self.decay_seconds;
        params.attack_s = self.attack_seconds;
        params.accent = self.accent;
        params.tuning_st = self.tuning_semitones;
    }

    /// Read one parameter at its full stored precision.
    #[must_use]
    pub const fn message(&self, parameter: Parameter) -> Message {
        match parameter {
            Parameter::Cutoff => Message::CutoffHz(self.cutoff_hz),
            Parameter::Resonance => Message::Resonance(self.resonance),
            Parameter::EnvMod => Message::EnvOctaves(self.env_octaves),
            Parameter::Decay => Message::DecaySeconds(self.decay_seconds),
            Parameter::Tuning => Message::TuningSemitones(self.tuning_semitones),
            Parameter::Attack => Message::AttackSeconds(self.attack_seconds),
            Parameter::Accent => Message::Accent(self.accent),
            Parameter::Overdrive => Message::Overdrive(self.overdrive),
            Parameter::Waveform => Message::Waveform(self.waveform),
            Parameter::Muffler => Message::Muffler(self.muffler),
        }
    }

    /// Write an editable program control. Returns false for events and invalid
    /// values, following the voice's message inlet.
    pub fn set(&mut self, message: Message) -> bool {
        if !message.is_valid() {
            return false;
        }
        match message {
            Message::CutoffHz(v) => self.cutoff_hz = v,
            Message::Resonance(v) => self.resonance = v,
            Message::EnvOctaves(v) => self.env_octaves = v,
            Message::DecaySeconds(v) => self.decay_seconds = v,
            Message::TuningSemitones(v) => self.tuning_semitones = v,
            Message::AttackSeconds(v) => self.attack_seconds = v,
            Message::Accent(v) => self.accent = v,
            Message::Overdrive(v) => self.overdrive = v,
            Message::Waveform(shape) => self.waveform = shape,
            Message::Muffler(mode) => self.muffler = mode,
            _ => return false,
        }
        true
    }

    /// Nearest controller position for a panel or MIDI readback.
    #[must_use]
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "The nearest controller position is bounded to 0..=127."
    )]
    pub fn midi_value(&self, parameter: Parameter) -> u8 {
        let unit = match parameter {
            Parameter::Cutoff => micromath::F32Ext::log2(self.cutoff_hz / 62.5) / 7.0,
            Parameter::Resonance => self.resonance,
            Parameter::EnvMod => ENV_OCTAVES.unit(self.env_octaves),
            Parameter::Decay => DECAY_SECONDS.unit(self.decay_seconds),
            Parameter::Tuning => {
                let scale = if self.tuning_semitones < 0.0 {
                    64.0
                } else {
                    63.0
                };
                (64.0 + self.tuning_semitones * (scale / 12.0)) / 127.0
            }
            Parameter::Attack => self.attack_seconds / 0.060,
            Parameter::Accent => self.accent,
            Parameter::Overdrive => self.overdrive,
            Parameter::Waveform => {
                return if self.waveform == Waveform::Sawtooth {
                    0
                } else {
                    127
                };
            }
            Parameter::Muffler => {
                return match self.muffler {
                    Muffler::Off => 0,
                    Muffler::One => 64,
                    Muffler::Two => 127,
                };
            }
        };
        (127.0 * unit.clamp(0.0, 1.0) + 0.5) as u8
    }
}

impl Default for Program {
    fn default() -> Self {
        Self::from_voice(&VoiceParams::default(), Muffler::Off, 0.0)
    }
}

impl From<FactoryPreset> for Program {
    fn from(preset: FactoryPreset) -> Self {
        let p = preset.patch();
        Self {
            waveform: p.waveform,
            muffler: p.muffler,
            cutoff_hz: f32::from(p.cutoff_hz),
            resonance: f32::from(p.resonance) / 100.0,
            env_octaves: f32::from(p.env_semitones) / 12.0,
            decay_seconds: f32::from(p.decay) / 100.0,
            attack_seconds: f32::from(p.attack_us) / 1_000_000.0,
            accent: f32::from(p.accent) / 100.0,
            overdrive: f32::from(p.overdrive) / 36.0,
            tuning_semitones: 0.0,
        }
    }
}

impl Tb303 {
    /// Snapshot the voice's current controls before LFO modulation.
    #[must_use]
    pub fn program(&self) -> Program {
        Program::from_voice(&self.params, self.muffler(), self.overdrive())
    }
}

/// The program and parameter owners of one performing 303.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Performance {
    base: Program,
    ownership: ParameterOwnership<{ Parameter::ALL.len() }>,
}

impl Performance {
    /// Start with the program in control of every parameter. Returns `None`
    /// if any setting is outside the voice's accepted range.
    #[must_use]
    pub fn new(base: Program) -> Option<Self> {
        base.is_valid().then_some(Self {
            base,
            ownership: ParameterOwnership::new(),
        })
    }

    /// Underlying program, including live edits made while a clip owns a knob.
    #[must_use]
    pub const fn base(&self) -> &Program {
        &self.base
    }

    /// Source of a parameter's sounding value before modulation.
    #[must_use]
    pub const fn owner(&self, parameter: Parameter) -> ParameterOwner {
        self.ownership.owner(parameter as usize)
    }

    /// Seven-bit clip value currently driving the parameter, when automation owns it.
    #[must_use]
    pub fn automated(&self, parameter: Parameter) -> Option<u8> {
        self.ownership.automated(parameter as usize)
    }

    /// Read the sounding value before modulation.
    #[must_use]
    pub fn effective(&self, parameter: Parameter) -> Message {
        self.ownership
            .automated(parameter as usize)
            .map_or_else(|| self.base.message(parameter), |v| parameter.message(v))
    }

    /// Snapshot all sounding controls before modulation.
    #[must_use]
    pub fn effective_program(&self) -> Program {
        let mut program = self.base;
        for p in Parameter::ALL {
            if let Some(v) = self.ownership.automated(p as usize) {
                program.set(p.message(v));
            }
        }
        program
    }

    /// Store a seven-bit live edit and return the message that should reach
    /// the voice now, if the selected policy lets the edit sound.
    pub fn manual(
        &mut self,
        parameter: Parameter,
        value: u8,
        policy: ManualPolicy,
    ) -> Option<Message> {
        if value > 127 {
            return None;
        }
        self.edit(parameter.message(value), policy)
    }

    /// Edit a parameter in native voice units. An accepted edit updates the
    /// base even if active automation suppresses its immediate DSP message.
    /// Notes, modulation and invalid values leave both program and owner intact.
    pub fn edit(&mut self, message: Message, policy: ManualPolicy) -> Option<Message> {
        let parameter = Parameter::from_message(message)?;
        if !self.base.set(message) {
            return None;
        }
        self.ownership
            .manual(parameter as usize, policy)
            .then_some(message)
    }

    /// Accept a seven-bit clip write unless this parameter has a manual owner.
    pub fn automate(&mut self, parameter: Parameter, value: u8) -> Option<Message> {
        self.ownership
            .automate(parameter as usize, value)
            .then(|| parameter.message(value))
    }

    /// Apply a new factory program under existing owners. Clip values keep
    /// sounding and manual claims survive until the clip boundary.
    pub fn recall(&mut self, preset: FactoryPreset, send: impl FnMut(Message)) {
        self.recall_program(preset.into(), send);
    }

    /// Recall an editable program under the existing owners. An invalid
    /// setting rejects the whole program before any message is sent.
    pub fn recall_program(&mut self, program: Program, mut send: impl FnMut(Message)) -> bool {
        if !program.is_valid() {
            return false;
        }
        self.base = program;
        for parameter in Parameter::ALL {
            send(self.base.message(parameter));
        }
        // Restore overrides at the same frame after installing the whole
        // program. The Muffler begins a new crossfade on each switch change.
        for parameter in Parameter::ALL {
            if let Some(value) = self.ownership.automated(parameter as usize) {
                send(parameter.message(value));
            }
        }
        true
    }

    /// Give one parameter back to the program. Returns the exact underlying
    /// setting when the voice needs to replace a clip value.
    pub fn release(&mut self, parameter: Parameter) -> Option<Message> {
        self.ownership
            .release(parameter as usize)
            .map(|_| self.base.message(parameter))
    }

    /// Release all clip and manual claims and restore exactly the program
    /// values that were hidden under clip automation.
    pub fn release_clip(&mut self, mut send: impl FnMut(Message)) {
        for parameter in Parameter::ALL {
            if let Some(message) = self.release(parameter) {
                send(message);
            }
        }
    }
}
