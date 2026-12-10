use crate::Organ;
use wavegraph_ui::{
    ColorPair, ColorScheme, Colorable,
    palette::{DARK_INK, ScopeColors},
};

impl Colorable for Organ {
    // M1 charcoal, electric lime and a cool readout.
    const COLOR_SCHEME: ColorScheme = ColorScheme {
        face: 0x211C42,
        surface: 0x42386B,
        ink: 0xE7F7EF,
        muted: 0x8C92BD,
        accent: 0xDEEF21,
        selected: ColorPair::new(0xCEE74A, DARK_INK),
        scope: ScopeColors {
            glass: 0x211C42,
            grid: 0x39344A,
            trace: 0xBDCB21,
        },
        scope_center: 0x5A5552,
        scope_peak: 0xF7FB5A,
    };
}
