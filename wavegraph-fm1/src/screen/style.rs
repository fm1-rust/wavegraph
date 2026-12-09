//! Shared faceplate, control and oscilloscope colors for each instrument.
use crate::{
    instrument::Part,
    scope::{GRID, Stripes},
};
use fm1_graphics::{Rgb565, WaveformStyle, embedded_graphics::pixelcolor::RgbColor};
use wavegraph_ui::{
    embedded::{rgb565, tb303},
    palette::{self, rack},
};

pub(super) struct InstrumentStyle {
    pub face: Rgb565,
    pub surface: Rgb565,
    pub ink: Rgb565,
    pub muted: Rgb565,
    pub accent: Rgb565,
    pub selected: RowColors,
    pub scope: WaveformStyle,
    pub peak: Rgb565,
    pub stripes: Stripes,
}

/// A fill and the text or marker painted directly on it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct RowColors {
    pub fill: Rgb565,
    pub ink: Rgb565,
}

impl RowColors {
    pub const fn new(fill: Rgb565, ink: Rgb565) -> Self {
        Self { fill, ink }
    }
}

type Color = Rgb565;
const DARK_INK: Color = rgb(1, 2, 2);

const fn scope(background: Color, grid: Color, center: Color, trace: Color) -> WaveformStyle {
    WaveformStyle {
        background,
        grid,
        center,
        trace,
        grid_x: GRID,
        grid_y: GRID,
    }
}

const fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color::new(r, g, b)
}

// FM-1 adds a zero line and a short phosphor tail to the shared scope.
const fn display_scope(colors: palette::ScopeColors, center: Color) -> WaveformStyle {
    scope(
        rgb565(colors.glass),
        rgb565(colors.grid),
        center,
        rgb565(colors.trace),
    )
}

pub(super) const RACK: InstrumentStyle = InstrumentStyle {
    stripes: Stripes::Normal,
    face: rgb565(rack::BACK),
    surface: rgb565(rack::PLATE),
    ink: rgb565(rack::TEXT),
    muted: rgb565(rack::MUTED),
    accent: rgb565(rack::LEVEL),
    selected: RowColors::new(rgb565(rack::LEVEL), rgb565(rack::INK)),
    peak: rgb565(rack::TEXT),
    scope: display_scope(palette::scope::MASTER, rgb565(rack::EDGE)),
};

// Monosynth and Polysynth share a neutral chassis and green phosphor display.
pub(super) const MONO: InstrumentStyle = InstrumentStyle {
    peak: rgb(26, 63, 23),
    scope: scope(rgb(0, 2, 1), rgb(2, 12, 4), rgb(4, 21, 7), rgb(9, 51, 11)),
    ..RACK
};
// M1 charcoal, electric lime and a cool readout.
pub(super) const ORGAN: InstrumentStyle = InstrumentStyle {
    stripes: Stripes::Fine,
    face: rgb(4, 7, 8),
    surface: rgb(8, 14, 13),
    ink: rgb(28, 61, 29),
    muted: rgb(17, 36, 23),
    accent: rgb(27, 59, 4),
    selected: RowColors::new(rgb(25, 57, 9), DARK_INK),
    peak: rgb(30, 62, 11),
    scope: scope(rgb(4, 7, 8), rgb(7, 13, 9), rgb(11, 21, 10), rgb(23, 50, 4)),
};
// Brushed silver and oxide-red legends.
pub(super) const TB303: InstrumentStyle = InstrumentStyle {
    stripes: Stripes::Fine,
    face: tb303::METAL,
    surface: tb303::SURFACE,
    ink: tb303::GRAPHITE,
    muted: tb303::SHADOW,
    accent: tb303::OXIDE,
    selected: RowColors::new(tb303::SELECTED, Color::WHITE),
    peak: tb303::PEAK,
    scope: scope(
        tb303::SCOPE_BACKGROUND,
        tb303::SCOPE_GRID,
        tb303::SCOPE_CENTER,
        tb303::SCOPE_TRACE,
    ),
};
// The three independent 303 curves share their legend inks with the sequencer.
pub(super) const ACID_LANES: [Color; 3] = [TB303.ink, TB303.accent, rgb(1, 20, 17)];

// Charcoal 808 chassis, warm white legends and amber lamps.
pub(super) const TR808: InstrumentStyle = InstrumentStyle {
    stripes: Stripes::Wide,
    face: rgb565(palette::TR808.body),
    surface: rgb565(palette::TR808.keys[0]),
    ink: rgb565(palette::TR808.ink),
    muted: rgb565(palette::TR808.legend),
    accent: rgb565(palette::TR808.accent),
    selected: RowColors::new(rgb565(palette::TR808.accent), rgb565(rack::INK)),
    peak: rgb565(palette::drums::STRIKE_808),
    scope: display_scope(palette::scope::TR808, rgb(12, 20, 6)),
};
// On the 909's light face, use a darker orange for small printed labels.
pub(super) const TR909: InstrumentStyle = InstrumentStyle {
    stripes: Stripes::Wide,
    face: rgb565(palette::TR909.body),
    surface: rgb565(palette::TR909.keys[0]),
    ink: rgb565(palette::TR909.ink),
    muted: rgb565(palette::TR909.legend),
    accent: rgb(18, 13, 1),
    selected: RowColors::new(rgb(16, 10, 1), Color::WHITE),
    peak: rgb565(palette::drums::STRIKE_909.1),
    scope: display_scope(palette::scope::TR909, rgb565(palette::drums::OFF_909.1)),
};
// Midnight blue with amber legends and a cyan trace.
pub(super) const JP8080: InstrumentStyle = InstrumentStyle {
    stripes: Stripes::Fine,
    face: rgb(3, 10, 17),
    surface: rgb(5, 17, 22),
    ink: rgb(26, 54, 30),
    muted: rgb(14, 38, 26),
    accent: rgb(31, 44, 7),
    selected: RowColors::new(rgb(31, 48, 10), DARK_INK),
    peak: rgb(25, 63, 31),
    scope: scope(
        rgb(1, 6, 10),
        rgb(3, 15, 18),
        rgb(5, 22, 23),
        rgb(7, 54, 30),
    ),
};
// Microwave I's blue-violet panel and red data wheel.
pub(super) const MICROWAVE: InstrumentStyle = InstrumentStyle {
    stripes: Stripes::Normal,
    face: rgb(7, 10, 18),
    surface: rgb(11, 16, 23),
    ink: rgb(29, 57, 31),
    muted: rgb(20, 35, 26),
    accent: rgb(31, 23, 17),
    selected: RowColors::new(rgb(31, 52, 24), DARK_INK),
    peak: rgb(31, 47, 24),
    scope: scope(
        rgb(3, 4, 9),
        rgb(7, 10, 16),
        rgb(10, 16, 20),
        rgb(30, 23, 18),
    ),
};
// MKS rack: charcoal case, blue stripe and luminous green LCD.
pub(super) const HOOVER: InstrumentStyle = InstrumentStyle {
    stripes: Stripes::Normal,
    face: rgb(3, 6, 4),
    surface: rgb(5, 13, 12),
    ink: rgb(29, 58, 29),
    muted: rgb(11, 36, 29),
    accent: rgb(8, 34, 30),
    selected: RowColors::new(rgb(14, 60, 23), DARK_INK),
    peak: rgb(24, 62, 26),
    scope: scope(
        rgb(3, 6, 4),
        rgb(5, 13, 12),
        rgb(8, 34, 30),
        rgb(14, 60, 23),
    ),
};
// DX-style brown/turquoise membrane panel and inverse green LCD.
pub(super) const FM: InstrumentStyle = InstrumentStyle {
    stripes: Stripes::Normal,
    face: rgb(7, 10, 6),
    surface: rgb(6, 20, 13),
    ink: rgb(30, 59, 27),
    muted: rgb(18, 39, 20),
    accent: rgb(12, 54, 22),
    selected: RowColors::new(rgb(14, 56, 24), DARK_INK),
    peak: rgb(2, 6, 4),
    scope: scope(
        rgb(20, 45, 13),
        rgb(18, 41, 12),
        rgb(15, 34, 10),
        rgb(3, 10, 4),
    ),
};
// Emulator II's blue panel and pale legends. The sample readout retains its LCD.
pub(super) const SAMPLER: InstrumentStyle = InstrumentStyle {
    stripes: Stripes::Normal,
    face: rgb(6, 21, 29),
    surface: rgb(4, 15, 23),
    ink: rgb(30, 60, 31),
    muted: rgb(22, 43, 29),
    accent: rgb(19, 54, 31),
    selected: RowColors::new(rgb(24, 62, 31), DARK_INK),
    peak: rgb(28, 61, 31),
    scope: scope(
        rgb(2, 7, 13),
        rgb(4, 14, 21),
        rgb(7, 22, 26),
        rgb(16, 45, 31),
    ),
};

pub(super) fn mix(a: Color, b: Color) -> Color {
    rgb(
        a.r().midpoint(b.r()),
        a.g().midpoint(b.g()),
        a.b().midpoint(b.b()),
    )
}

impl InstrumentStyle {
    pub(super) fn for_part(part: Part) -> &'static Self {
        match part {
            Part::Mono | Part::Polysynth => &MONO,
            Part::Organ => &ORGAN,
            Part::Bass => &TB303,
            Part::Tr808 => &TR808,
            Part::Tr909 => &TR909,
            Part::Supersaw => &JP8080,
            Part::Wavetable => &MICROWAVE,
            Part::Hoover => &HOOVER,
            Part::Fm => &FM,
            Part::Sampler => &SAMPLER,
        }
    }

    pub(super) fn row(&self, selected: bool) -> RowColors {
        if selected {
            self.selected
        } else {
            RowColors::new(self.surface, self.ink)
        }
    }

    pub(super) fn panel(&self) -> WaveformStyle {
        scope(
            self.face,
            self.surface,
            mix(self.surface, self.muted),
            self.accent,
        )
    }

    pub(super) fn phosphor(&self, age: usize) -> (Color, Option<Color>) {
        let trace = self.scope.trace;
        match age {
            0..=3 => (self.peak, Some(mix(self.scope.background, self.peak))),
            4..=12 => (mix(self.peak, trace), None),
            _ => (trace, None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // WCAG relative luminance, with the encoded sRGB channels normalized from RGB565.
    fn luminance(color: Color) -> f64 {
        fn linear(value: u8, max: u8) -> f64 {
            let s = f64::from(value) / f64::from(max);
            if s <= 0.04045 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            }
        }
        0.2126 * linear(color.r(), 31)
            + 0.7152 * linear(color.g(), 63)
            + 0.0722 * linear(color.b(), 31)
    }

    fn contrast(a: Color, b: Color) -> f64 {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn selectors_stand_out_on_both_row_and_panel() {
        for part in Part::ALL {
            let theme = InstrumentStyle::for_part(part);
            let selected = theme.row(true);
            let normal = theme.row(false);
            for (role, a, b, minimum) in [
                ("selected vs idle fill", selected.fill, normal.fill, 4.5),
                ("selected vs panel", selected.fill, theme.face, 4.5),
                ("selected text", selected.ink, selected.fill, 7.0),
                ("idle text", normal.ink, normal.fill, 4.5),
                ("panel text", normal.ink, theme.face, 4.5),
            ] {
                let ratio = contrast(a, b);
                assert!(
                    ratio >= minimum,
                    "{part:?} {role}: {ratio:.3}:1 < {minimum}:1"
                );
            }
        }
    }

    #[test]
    fn rack_labels_and_focus_marks_stand_out_after_rgb565_conversion() {
        let selected = RACK.row(true);
        assert!(contrast(selected.fill, RACK.surface) >= 4.5);
        assert!(contrast(selected.ink, selected.fill) >= 7.0);

        for plate in [RACK.face, RACK.surface, rgb565(rack::SELECTED_PLATE)] {
            for (role, ink) in [
                ("primary", RACK.ink),
                ("secondary", RACK.muted),
                ("level and focus", RACK.accent),
                ("reverb", rgb565(rack::REVERB)),
                ("delay", rgb565(rack::DELAY)),
                ("EQ", rgb565(rack::EQ)),
                ("dynamics", rgb565(rack::DYNAMICS)),
            ] {
                let ratio = contrast(ink, plate);
                assert!(ratio >= 4.5, "{role} on {plate:?}: {ratio:.3}:1");
            }
        }
    }
}
