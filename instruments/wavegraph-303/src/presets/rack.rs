//! Channel settings for hosts that recall the complete FM-1 sound.
//!
//! The voice recalled by [`FactoryPreset::patch`] ends at its mono output.
//! [`FactoryPreset::rack`] describes how the FM-1 treats that signal. The
//! first insert is a channel saturator. The next slot can use the 909 kick
//! to duck the low band, sweep the saturated bass through a phaser, or pass
//! it through. The host supplies the sidechain and effect processors.
//!
//! The echo send uses 1/128 units and a repeating 16-step gate. Bit zero
//! selects the first step. Thus `0x1111` sends steps 1, 5, 9, and 13
//! when counted on the faceplate. The slicer has its own gate and depth.
//! The `spatial` switch requests the parallel Pump Panel bass and stereo
//! return from hosts that implement that routing.
//!
//! ```rust
//! use wavegraph_303::FactoryPreset;
//!
//! let rack = FactoryPreset::AcidPluck.rack();
//! assert!(rack.echo_steps.active(0));
//! assert!(!rack.echo_steps.active(1));
//! assert!(rack.echo_steps.active(4));
//! assert_eq!(rack.echo_send, 100);
//! ```

use super::FactoryPreset;
use wavegraph_fx::{PhaserControls, SaturatorControls, SlicerControls, StepPattern};

/// The second insert, following the saturator.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SecondInsert {
    /// Empty slot.
    None,
    /// Key the low-band compressor from the 909 kick.
    KickSidechain {
        /// Depth in percent.
        depth: u8,
        /// Crossover frequency in Hz.
        split_hz: u16,
    },
    /// Sweep the saturated voice with a phaser.
    Phaser(PhaserControls),
}

/// Channel inserts, sends, and Beat FX belonging to one bass line.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RackPreset {
    /// First insert.
    pub saturator: SaturatorControls,
    /// Processor following the saturator.
    pub second_insert: SecondInsert,
    /// Echo send level in 1/128 units.
    pub echo_send: u8,
    /// Use the FM-1's parallel Pump Panel bass and stereo return.
    pub spatial: bool,
    /// Steps that feed the echo.
    pub echo_steps: StepPattern,
    /// Slicer depth and bypass.
    pub slicer: SlicerControls,
    /// Steps that open the slicer.
    pub slicer_steps: StepPattern,
}

impl FactoryPreset {
    /// Channel settings to recall with the voice in a rack.
    #[must_use]
    pub const fn rack(self) -> RackPreset {
        const FACTORY: RackPreset = RackPreset {
            saturator: SaturatorControls {
                drive: 80,
                mix: 96,
                level: 28,
                ..SaturatorControls::INITIAL
            },
            second_insert: SecondInsert::KickSidechain {
                depth: 75,
                split_hz: 180,
            },
            echo_send: 104,
            spatial: false,
            echo_steps: StepPattern::ALL,
            slicer: SlicerControls::INITIAL,
            slicer_steps: StepPattern::FIRST_HALF,
        };

        // Other sounds inherit the first channel's routing except where
        // their insert, send, or step settings call for a different effect.
        match self {
            Self::AcidHouse => FACTORY,
            Self::Harmony => RackPreset {
                echo_send: 112,
                ..FACTORY
            },
            Self::PumpPanel => RackPreset {
                saturator: saturation(120, 88, 128),
                second_insert: SecondInsert::None,
                echo_send: 0,
                spatial: true,
                ..FACTORY
            },
            Self::RebirthBite => RackPreset {
                saturator: saturation(112, 80, 128),
                echo_send: 72,
                ..FACTORY
            },
            Self::RubberSqr => RackPreset {
                saturator: saturation(96, 96, 0),
                echo_send: 48,
                ..FACTORY
            },
            Self::AcidPluck => RackPreset {
                saturator: saturation(80, 96, 8),
                second_insert: SecondInsert::Phaser(PhaserControls {
                    rate: 10,
                    depth: 80,
                    feedback: 32,
                    mix: 40,
                    ..PhaserControls::INITIAL
                }),
                echo_send: 100,
                echo_steps: StepPattern::from_bits(0x1111),
                ..FACTORY
            },
            Self::DevilDrive => RackPreset {
                saturator: saturation(128, 128, 128),
                echo_send: 48,
                echo_steps: StepPattern::from_bits(0x1111),
                slicer: SlicerControls {
                    depth: 56,
                    enabled: true,
                },
                slicer_steps: StepPattern::from_bits(0x3f3f),
                ..FACTORY
            },
        }
    }
}

const fn saturation(drive: u8, level: u8, shape: u8) -> SaturatorControls {
    SaturatorControls {
        drive,
        level,
        shape,
        mix: 128,
        enabled: true,
    }
}
