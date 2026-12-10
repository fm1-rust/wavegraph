/// Number of numbered clips in each factory bank.
pub const SLOTS: usize = 16;

/// Resolution of the compiled MIDI events.
pub const TICKS_PER_BEAT: u16 = 32;

/// Length of one 4/4 bar at the factory resolution.
pub const TICKS_PER_BAR: u16 = TICKS_PER_BEAT * 4;
