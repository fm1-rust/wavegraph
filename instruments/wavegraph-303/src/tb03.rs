//! Controller mapping for factory clips that also play an external TB-03.

use crate::Parameter;

/// Latch glide for subsequent note-ons.
pub const SLIDE_CC: u8 = 102;

/// Delay time and feedback on the external instrument.
pub const DELAY_CCS: [u8; 2] = [18, 19];

/// Resolve a controller on the internal bass voice. The TB-03's delay
/// controllers are routed separately; CC18 addresses Muffler only when
/// addressing WaveGraph's native parameter map.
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
