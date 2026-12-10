//! Opaque sRGB colors in `0xRRGGBB` form for WaveGraph panels.

use crate::DialColors;

/// Near-black lettering on illuminated synth controls.
pub const DARK_INK: u32 = 0x080810;

/// Mint ink for the two-line rack wordmark.
pub const WORDMARK: u32 = 0x8CE0BB;

/// Shared mixer, effects and transport controls.
pub mod rack {
    /// Recesses and the space between device plates.
    pub const BACK: u32 = 0x202525;
    /// Device face and control groups.
    pub const PLATE: u32 = 0x2D3434;
    /// Raised controls and the backing behind a focused row.
    pub const SELECTED_PLATE: u32 = 0x383D3A;
    /// Separators, idle buttons and dial rims.
    pub const EDGE: u32 = 0x4F5C5A;
    /// Primary labels on dark plates.
    pub const TEXT: u32 = 0xECF0EB;
    /// Secondary legends on dark plates.
    pub const MUTED: u32 = 0xBAC6C1;
    /// Dark ink on light controls.
    pub const INK: u32 = 0x171B19;
    /// Output level, channel enable and mixer navigation.
    pub const LEVEL: u32 = super::WORDMARK;
    /// Reverb return and its channel sends.
    pub const REVERB: u32 = 0x9BC9EA;
    /// Delay return, echo gates and delay sends.
    pub const DELAY: u32 = 0xA9A5EB;
    /// EQ, filter controls and the first insert slot.
    pub const EQ: u32 = 0xE5BD79;
    /// Dynamics and the second insert slot.
    pub const DYNAMICS: u32 = 0xED9D83;
    /// Running step or active playback.
    pub const LIVE: u32 = 0xBADE77;
    /// Upper range of a level meter.
    pub const HOT: u32 = 0xF2C56D;
    /// Top segment of a level meter.
    pub const PEAK: u32 = 0xEA745E;
}

/// Printed panel, switches and activity color for an instrument.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Faceplate {
    /// Chassis surrounding the controls.
    pub body: u32,
    /// Primary lettering.
    pub ink: u32,
    /// Secondary lettering.
    pub legend: u32,
    /// Lit edge of the chassis.
    pub edge: u32,
    /// Recessed edge or seam.
    pub seam: u32,
    /// Alternating key or bank surfaces.
    pub keys: [u32; 2],
    /// Instrument activity and channel identification.
    pub accent: u32,
}

/// Silver bass-line panel with red lamps.
pub const TB303: Faceplate = Faceplate {
    body: 0xCBCCCE,
    ink: 0x18191B,
    legend: 0x333438,
    edge: 0xEFF0F1,
    seam: 0x85868A,
    keys: [0xDADBDD, 0xB8BABD],
    accent: 0xE2362E,
};

/// Silver bass-line knobs with a dark position mark.
pub const TB303_DIAL: DialColors<u32> = DialColors {
    shadow: 0x8E9093,
    skirt: 0x54565A,
    bevel: 0xF4F5F5,
    cap: 0xD9DADC,
    tick: 0x191A1C,
    pointer: 0x191A1C,
};

/// Bass-line legends, readouts and lamps shared with the RGB565 adapter.
pub mod bass {
    /// Oxide-red ink for small legends on silver.
    pub const OXIDE: u32 = 0x80251E;
    /// Unlit red lens and selected control background.
    pub const LAMP_OFF: u32 = 0x672824;
    /// Zero line on the scope glass.
    pub const SCOPE_CENTER: u32 = 0x774447;
    /// Warm highlight on a struck lamp or the leading edge of the scope trace.
    pub const PEAK: u32 = 0xFFE6BA;
}

/// Charcoal drum panel with warm white lettering.
pub const TR808: Faceplate = Faceplate {
    body: 0x202122,
    ink: 0xF4F0E5,
    legend: 0xD3D0C6,
    edge: 0x48494A,
    seam: 0x555653,
    keys: [0x363638, 0x2D2D2F],
    accent: 0xF2AA48,
};

/// Four banks of 808 step switches, from red through cream.
pub const TR808_KEYS: [u32; 4] = [0xC8513D, 0xD78642, 0xD3AC53, 0xD8D0B4];

/// Ivory drum panel with graphite lettering and orange lamps.
pub const TR909: Faceplate = Faceplate {
    body: 0xE5E2D7,
    ink: 0x303132,
    legend: 0x494A48,
    edge: 0xFAF7EC,
    seam: 0x918F86,
    keys: [0xC7C5BD, 0xD3D0C7],
    accent: 0xE36D28,
};

/// Drum switch lamps. The 909 lenses have a reflected strip inside each lens.
pub mod drums {
    /// Recess around either lamp.
    pub const RIM: u32 = 0x302D2A;
    /// Unlit 808 lens.
    pub const OFF_808: u32 = 0x39221C;
    /// Programmed step or decaying hit.
    pub const ON_808: u32 = 0xD77930;
    /// Accented 808 step.
    pub const ACCENT_808: u32 = 0xFFBB62;
    /// 808 strike.
    pub const STRIKE_808: u32 = 0xFFF1AB;
    /// Unlit 909 lens and reflection.
    pub const OFF_909: (u32, u32) = (0x5D483B, 0x786353);
    /// Programmed step or decaying hit, with reflection.
    pub const ON_909: (u32, u32) = (0xDA6A28, 0xFFAD59);
    /// 909 strike and reflection.
    pub const STRIKE_909: (u32, u32) = (0xFF8E37, 0xFFF1C9);
}

/// Glass, graticule and waveform colors for an oscilloscope.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ScopeColors<C = u32> {
    /// Background of the display.
    pub glass: C,
    /// Grid printed on the glass.
    pub grid: C,
    /// Waveform at full brightness.
    pub trace: C,
}

/// Rack and instrument oscilloscope screens.
pub mod scope {
    use super::ScopeColors;

    /// Master output.
    pub const MASTER: ScopeColors = ScopeColors {
        glass: super::rack::INK,
        grid: 0x35443A,
        trace: 0xA5E4BC,
    };
    /// Bass-line output.
    pub const TB303: ScopeColors = ScopeColors {
        glass: 0x27191C,
        grid: 0x4E3033,
        trace: 0xFF7967,
    };
    /// 808 output.
    pub const TR808: ScopeColors = ScopeColors {
        glass: 0x251F18,
        grid: 0x4D402C,
        trace: 0xF8C16B,
    };
    /// 909 output.
    pub const TR909: ScopeColors = ScopeColors {
        glass: 0x2B211C,
        grid: 0x514035,
        trace: 0xFF9F60,
    };
}
