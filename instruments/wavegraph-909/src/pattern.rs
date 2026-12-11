//! Two-bar audition pattern for the full kit.

use crate::Voice::{self, *};

/// Two bars of straight sixteenths. Each slice lists the voices struck together.
/// The kick plays every quarter, with a snare and clap backbeat, offbeat hats, and ride accents.
///
/// Listen to the first beat. The kick, closed hat, and ride start on step 1.
/// Step 2 is empty, so those voices keep ringing. The open hat on step 3
/// cuts off any remaining closed hat. The closed hat on step 4 cuts the open
/// hat short, while the ride continues through both strikes.
///
/// The caller supplies the clock. The `cymbals` example at 126 BPM and
/// 44.1 kHz renders `44_100 * 60 / (126 * 4) = 5_250` frames between steps.
/// It renders an extra bar of empty steps so the last hits can decay.
pub const DEMO_PATTERN: [&[Voice]; 32] = [
    &[Kick, ClosedHat, Ride],
    &[],
    &[OpenHat],
    &[ClosedHat],
    &[Kick, Snare, Clap],
    &[],
    &[OpenHat],
    &[ClosedHat],
    &[Kick, ClosedHat],
    &[],
    &[OpenHat, Ride],
    &[ClosedHat],
    &[Kick, Snare, Clap],
    &[],
    &[OpenHat],
    &[ClosedHat],
    &[Kick, ClosedHat, Ride],
    &[],
    &[OpenHat],
    &[ClosedHat],
    &[Kick, Snare, Clap],
    &[],
    &[OpenHat, Ride],
    &[ClosedHat],
    &[Kick, ClosedHat],
    &[],
    &[OpenHat],
    &[ClosedHat],
    &[Kick, Snare, Clap],
    &[ClosedHat],
    &[OpenHat, Ride],
    &[ClosedHat],
];
