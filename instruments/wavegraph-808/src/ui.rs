//! Faceplate legends and colors for the same voice identities used by MIDI
//! and the dry stems. Deriving lane metadata from `Voice::ALL` keeps the
//! sequencer's rows in signal-outlet order.

use crate::Tr808;
use wavegraph_ui::{
    ColorPair, ColorScheme, Colorable,
    palette::{TR808, drums, rack, scope},
};

impl Colorable for Tr808 {
    const COLOR_SCHEME: ColorScheme = ColorScheme {
        face: TR808.body,
        surface: TR808.keys[0],
        ink: TR808.ink,
        muted: TR808.legend,
        accent: TR808.accent,
        selected: ColorPair::new(TR808.accent, rack::INK),
        scope: scope::TR808,
        scope_center: 0x635131,
        scope_peak: drums::STRIKE_808,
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
            Self::Cowbell => "COWBELL",
        }
    }

    /// Molded switch color for this voice on the charcoal kit.
    #[must_use]
    pub const fn key_color(self) -> u32 {
        use wavegraph_ui::palette::TR808_KEYS;

        match self {
            Self::Kick => TR808_KEYS[0],
            Self::Snare | Self::ClosedHat => TR808_KEYS[1],
            Self::OpenHat | Self::Clap => TR808_KEYS[2],
            Self::Cowbell => TR808_KEYS[3],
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

impl crate::Controls {
    /// Rotary control legends in bass drum, then snare order.
    pub const LABELS: [&'static str; 4] = ["KICK TONE", "KICK DECAY", "SNARE TONE", "SNAPPY"];

    /// Current positions in the same order as the panel legends.
    #[must_use]
    pub const fn knobs(self) -> [u8; 4] {
        [
            self.kick_tone,
            self.kick_decay,
            self.snare_tone,
            self.snappy,
        ]
    }

    /// Read bass and snare settings from their four panel positions.
    #[must_use]
    pub const fn from_knobs([kick_tone, kick_decay, snare_tone, snappy]: [u8; 4]) -> Self {
        Self {
            kick_tone,
            kick_decay,
            snare_tone,
            snappy,
        }
    }
}
