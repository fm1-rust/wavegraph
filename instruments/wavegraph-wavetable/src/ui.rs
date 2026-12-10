use crate::Wavetable;
use wavegraph_ui::{
    ColorPair, ColorScheme, Colorable,
    palette::{DARK_INK, ScopeColors},
};

impl Colorable for Wavetable<'_> {
    // Microwave I blue-violet panel and red data wheel.
    const COLOR_SCHEME: ColorScheme = ColorScheme {
        face: 0x392894,
        surface: 0x5A41BD,
        ink: 0xEFE7FF,
        muted: 0xA58ED6,
        accent: 0xFF5D8C,
        selected: ColorPair::new(0xFFD3C6, DARK_INK),
        scope: ScopeColors {
            glass: 0x18104A,
            grid: 0x392884,
            trace: 0xF75D94,
        },
        scope_center: 0x5241A5,
        scope_peak: 0xFFBEC6,
    };
}
