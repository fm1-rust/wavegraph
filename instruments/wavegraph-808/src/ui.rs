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
