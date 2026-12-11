//! Controller mapping for factory clips that also play an external TB-03.
//!
//! The same CC number can mean different things to a host playing a Roland
//! clip and to one editing a WaveGraph [`Parameter`] directly. In particular,
//! CC18 is delay time in the [TB-03 MIDI implementation chart] and Muffler
//! position in the native map. Use [`parameter`] to resolve the part of a
//! TB-03 clip that belongs to the internal voice. The host handles delay
//! time and feedback ([`DELAY_CCS`]) and latches [`SLIDE_CC`] for subsequent
//! note-ons. The resolver also accepts WaveGraph's other native controls,
//! including its extensions for attack and waveform.
//!
//! ```
//! use wavegraph_303::{Parameter, tb03};
//!
//! assert_eq!(tb03::parameter(74), Some(Parameter::Cutoff));
//! assert_eq!(tb03::parameter(18), None);
//! assert_eq!(Parameter::from_cc(18), Some(Parameter::Muffler));
//! ```
//!
//! [TB-03 MIDI implementation chart]: https://static.roland.com/assets/media/pdf/TB-03_MIDI_Imple_e01_W.pdf

use crate::Parameter;

/// Latch glide for subsequent note-ons.
pub const SLIDE_CC: u8 = 102;

/// Delay time and feedback on the external instrument.
pub const DELAY_CCS: [u8; 2] = [18, 19];

/// Resolve a CC number on the internal bass voice when playing a TB-03 clip.
/// Both delay controllers return `None`. Other numbers use [`Parameter::from_cc`].
#[must_use]
pub fn parameter(cc: u8) -> Option<Parameter> {
    if DELAY_CCS.contains(&cc) {
        return None;
    }
    Parameter::from_cc(cc)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tb03_echo_controllers_leave_the_native_muffler_alone() {
        assert_eq!(Parameter::from_cc(18), Some(Parameter::Muffler));
        for cc in DELAY_CCS {
            assert_eq!(parameter(cc), None);
        }
        assert_eq!(parameter(SLIDE_CC), None);
        for p in Parameter::ALL
            .into_iter()
            .filter(|p| *p != Parameter::Muffler)
        {
            assert_eq!(parameter(p.cc()), Some(p));
        }
    }
}
