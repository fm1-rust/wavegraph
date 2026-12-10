use crate::Supersaw;
use wavegraph_ui::{
    ColorPair, ColorScheme, Colorable,
    palette::{DARK_INK, ScopeColors},
};

impl Colorable for Supersaw<'_> {
    // JP-8080 midnight blue with amber legends and a cyan trace.
    const COLOR_SCHEME: ColorScheme = ColorScheme {
        face: 0x18288C,
        surface: 0x2945B5,
        ink: 0xD6DBF7,
        muted: 0x739AD6,
        accent: 0xFFB239,
        selected: ColorPair::new(0xFFC352, DARK_INK),
        scope: ScopeColors {
            glass: 0x081852,
            grid: 0x183C94,
            trace: 0x39DBF7,
        },
        scope_center: 0x2959BD,
        scope_peak: 0xCEFFFF,
    };
}
