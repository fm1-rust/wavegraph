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
