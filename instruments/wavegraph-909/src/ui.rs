use crate::Tr909;
use wavegraph_ui::{
    ColorPair, ColorScheme, Colorable,
    palette::{TR909, drums, scope},
};

impl Colorable for Tr909<'_> {
    const COLOR_SCHEME: ColorScheme = ColorScheme {
        face: TR909.body,
        surface: TR909.keys[0],
        ink: TR909.ink,
        muted: TR909.legend,
        // Small printed legends on the ivory face need a darker orange than the lamps.
        accent: 0x943408,
        selected: ColorPair::new(0x842808, 0xFFFFFF),
        scope: scope::TR909,
        scope_center: drums::OFF_909.1,
        scope_peak: drums::STRIKE_909.1,
    };
}

impl crate::Voice {
    /// Short faceplate legend, also used for the pattern lane.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Kick => "KICK",
            Self::Snare => "SNARE",
            Self::Clap => "CLAP",
            Self::ClosedHat => "CH",
            Self::OpenHat => "OH",
            Self::Ride => "RIDE",
        }
    }

    /// Factory lanes, in the same order as the kit's dry outlets.
    pub const LANES: [(u8, &'static str); Self::ALL.len()] = {
        let mut lanes = [(0, ""); Self::ALL.len()];
        let mut i = 0;
        while i < lanes.len() {
            let voice = Self::ALL[i];
            lanes[i] = (voice.midi_note(), voice.label());
            i += 1;
        }
        lanes
    };
}

impl Tr909<'_> {
    /// Legends for the independent modeled voice decays in `set_decay` order.
    pub const DECAY_LABELS: [&'static str; 3] = ["KICK DECAY", "SNARE DECAY", "CLAP DECAY"];
}
