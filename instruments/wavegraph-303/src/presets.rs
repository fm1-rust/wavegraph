//! Factory sounds in the FM-1's original program order.

use crate::{Message, Muffler, Tb303, Waveform};
use wavegraph_core::{Preset, PresetBank};

#[cfg(feature = "rack-presets")]
pub mod rack;

/// The instrument's factory sounds.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FactoryPreset {
    /// Resonant saw bass from the first factory channel.
    AcidHouse,
    /// Short square bass from the second factory channel.
    Harmony,
    /// Driven square bass inspired by Pump Panel's remix of Confusion.
    PumpPanel,
    /// Resonant saw with moderate drive.
    RebirthBite,
    /// Hollow square bass with light drive.
    RubberSqr,
    /// Short, accented square pluck.
    AcidPluck,
    /// Hard-driven saw with the second Muffler position.
    DevilDrive,
}

/// Voice controls recalled by a factory preset, in panel units.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Patch {
    /// Oscillator shape.
    pub waveform: Waveform,
    /// Bass-preserving clipper position.
    pub muffler: Muffler,
    /// Filter cutoff in Hz.
    pub cutoff_hz: u16,
    /// Resonance in percent.
    pub resonance: u8,
    /// Filter envelope depth in semitones.
    pub env_semitones: u8,
    /// Filter envelope decay in ten-millisecond steps.
    pub decay: u8,
    /// VCA attack in microseconds.
    pub attack_us: u16,
    /// Accent amount in percent.
    pub accent: u8,
    /// Post-VCA overdrive in 36ths of full drive.
    pub overdrive: u8,
}

impl FactoryPreset {
    /// The bank in panel order.
    pub const ALL: [Self; 7] = [
        Self::AcidHouse,
        Self::Harmony,
        Self::PumpPanel,
        Self::RebirthBite,
        Self::RubberSqr,
        Self::AcidPluck,
        Self::DevilDrive,
    ];

    /// Settings for the instrument and its control surface. All factory sounds use concert pitch.
    #[must_use]
    pub const fn patch(self) -> Patch {
        const ACID: Patch = Patch {
            waveform: Waveform::Sawtooth,
            muffler: Muffler::Off,
            cutoff_hz: 315,
            resonance: 82,
            env_semitones: 36,
            decay: 33,
            attack_us: 1500,
            accent: 85,
            overdrive: 18,
        };
        match self {
            Self::AcidHouse => ACID,
            Self::Harmony => Patch {
                waveform: Waveform::Square,
                cutoff_hz: 707,
                resonance: 72,
                env_semitones: 26,
                decay: 21,
                attack_us: 1000,
                accent: 68,
                overdrive: 16,
                ..ACID
            },
            Self::PumpPanel => Patch {
                waveform: Waveform::Square,
                cutoff_hz: 500,
                resonance: 86,
                decay: 45,
                accent: 92,
                overdrive: 24,
                ..ACID
            },
            Self::RebirthBite => Patch {
                cutoff_hz: 397,
                resonance: 78,
                decay: 40,
                accent: 80,
                overdrive: 10,
                ..ACID
            },
            Self::RubberSqr => Patch {
                waveform: Waveform::Square,
                cutoff_hz: 250,
                resonance: 48,
                env_semitones: 20,
                decay: 26,
                accent: 65,
                overdrive: 3,
                ..ACID
            },
            Self::AcidPluck => Patch {
                waveform: Waveform::Square,
                cutoff_hz: 354,
                resonance: 86,
                env_semitones: 42,
                decay: 14,
                attack_us: 750,
                accent: 90,
                overdrive: 6,
                ..ACID
            },
            Self::DevilDrive => Patch {
                cutoff_hz: 445,
                resonance: 76,
                env_semitones: 32,
                decay: 42,
                accent: 88,
                overdrive: 28,
                muffler: Muffler::Two,
                ..ACID
            },
        }
    }
}

impl Preset for FactoryPreset {
    fn name(&self) -> &'static str {
        match self {
            Self::AcidHouse => "ACID HOUSE",
            Self::Harmony => "HARMONY",
            Self::PumpPanel => "PUMP PANEL",
            Self::RebirthBite => "REBIRTH BITE",
            Self::RubberSqr => "RUBBER SQR",
            Self::AcidPluck => "ACID PLUCK",
            Self::DevilDrive => "DEVIL DRIVE",
        }
    }

    fn description(&self) -> &'static str {
        match self {
            Self::AcidHouse => "Resonant saw, three-octave filter sweep and half drive.",
            Self::Harmony => "Short, bright square bass for the upper harmony line.",
            Self::PumpPanel => "Accented square with a resonant sweep into overdrive.",
            Self::RebirthBite => "Biting saw with a long filter sweep and moderate drive.",
            Self::RubberSqr => "Hollow square with a low cutoff and a touch of drive.",
            Self::AcidPluck => "Fast square pluck with a deep filter envelope.",
            Self::DevilDrive => "Hard-driven saw with strong accents and Muffler II.",
        }
    }
}

impl PresetBank for Tb303 {
    type Preset = FactoryPreset;

    fn presets(&self) -> &[Self::Preset] {
        &FactoryPreset::ALL
    }

    fn load_preset(&mut self, preset: Self::Preset) {
        let p = preset.patch();
        for message in [
            Message::Waveform(p.waveform),
            Message::Muffler(p.muffler),
            Message::CutoffHz(f32::from(p.cutoff_hz)),
            Message::Resonance(f32::from(p.resonance) / 100.0),
            Message::EnvOctaves(f32::from(p.env_semitones) / 12.0),
            Message::DecaySeconds(f32::from(p.decay) / 100.0),
            Message::TuningSemitones(0.0),
            Message::AttackSeconds(f32::from(p.attack_us) / 1_000_000.0),
            Message::Accent(f32::from(p.accent) / 100.0),
            Message::Overdrive(f32::from(p.overdrive) / 36.0),
        ] {
            self.apply(message);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recall_keeps_a_held_note_and_restores_edited_controls() {
        let mut bass = Tb303::new(44_100.);
        bass.apply(Message::FilterDriveDb(11.));
        bass.apply(Message::NoteOn {
            note: 43,
            accent: true,
            slide: false,
        });
        let mut block = [0.; 256];
        bass.render(&mut block);
        for i in 0..bass.presets().len() {
            let sound = bass.presets()[i];
            assert!(!sound.description().is_empty());
            assert!(bass.presets()[..i].iter().all(|p| p.name() != sound.name()));
            bass.apply(Message::CutoffHz(8000.));
            bass.apply(Message::TuningSemitones(-12.));
            bass.load_preset(sound);
            let patch = sound.patch();
            assert_eq!(bass.params.cutoff_hz, f32::from(patch.cutoff_hz));
            assert_eq!(bass.params.tuning_st, 0.);
            assert_eq!(bass.params.filter_drive_db, 11.);
            assert_eq!(bass.params.waveform, patch.waveform);
            assert_eq!(bass.muffler(), patch.muffler);
            bass.render(&mut block);
            assert!(block.iter().any(|&s| s != 0.));
        }
    }
}
