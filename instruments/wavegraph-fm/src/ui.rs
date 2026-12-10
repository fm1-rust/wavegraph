use crate::Fm;
use wavegraph_ui::{
    ColorPair, ColorScheme, Colorable,
    palette::{DARK_INK, ScopeColors},
};

impl Colorable for Fm<'_> {
    // DX-style brown and turquoise membrane panel with an inverse green LCD.
    const COLOR_SCHEME: ColorScheme = ColorScheme {
        face: 0x392831,
        surface: 0x31516B,
        ink: 0xF7EFDE,
        muted: 0x949EA5,
        accent: 0x63DBB5,
        selected: ColorPair::new(0x73E3C6, DARK_INK),
        scope: ScopeColors {
            glass: 0xA5B66B,
            grid: 0x94A663,
            trace: 0x182821,
        },
        scope_center: 0x7B8A52,
        scope_peak: 0x101821,
    };
}
