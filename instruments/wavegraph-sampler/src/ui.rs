use crate::ChannelSampler;
use wavegraph_ui::{
    ColorPair, ColorScheme, Colorable,
    palette::{DARK_INK, ScopeColors},
};

impl<const CHANNELS: usize> Colorable for ChannelSampler<'_, CHANNELS> {
    // Emulator II blue panel and pale legends.
    const COLOR_SCHEME: ColorScheme = ColorScheme {
        face: 0x3155EF,
        surface: 0x213CBD,
        ink: 0xF7F3FF,
        muted: 0xB5AEEF,
        accent: 0x9CDBFF,
        selected: ColorPair::new(0xC6FBFF, DARK_INK),
        scope: ScopeColors {
            glass: 0x101C6B,
            grid: 0x2138AD,
            trace: 0x84B6FF,
        },
        scope_center: 0x3959D6,
        scope_peak: 0xE7F7FF,
    };
}
