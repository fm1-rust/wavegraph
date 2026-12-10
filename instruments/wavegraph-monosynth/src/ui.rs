use crate::Monosynth;
use wavegraph_ui::{ColorScheme, Colorable, palette::ScopeColors};

impl Colorable for Monosynth<'_> {
    // A neutral rack chassis around a green phosphor display.
    const COLOR_SCHEME: ColorScheme = ColorScheme {
        scope: ScopeColors {
            glass: 0x000808,
            grid: 0x103021,
            trace: 0x4ACF5A,
        },
        scope_center: 0x215539,
        scope_peak: 0xD6FFBD,
        ..ColorScheme::RACK
    };
}
