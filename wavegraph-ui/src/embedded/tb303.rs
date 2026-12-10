//! RGB565 colors for the WaveGraph 303 faceplate and oscilloscope.

use super::rgb565;
use crate::{
    DialColors,
    palette::{TB303, TB303_DIAL, bass, scope},
};
use embedded_graphics::pixelcolor::Rgb565;

/// Silver faceplate.
pub const METAL: Rgb565 = rgb565(TB303.body);
/// Darker silver for inset surfaces.
pub const SURFACE: Rgb565 = rgb565(TB303.keys[1]);
/// Dark ink on metal, also used for the readout background.
pub const GRAPHITE: Rgb565 = rgb565(TB303.ink);
/// Bevels and secondary markings.
pub const SHADOW: Rgb565 = rgb565(TB303_DIAL.skirt);
/// Oxide-red ink for legends and automation marks on silver.
pub const OXIDE: Rgb565 = rgb565(bass::OXIDE);
/// Light switch actuators and readout legends.
pub const IVORY: Rgb565 = rgb565(TB303.edge);
/// Lit readout digits and highlights on graphite.
pub const LAMP: Rgb565 = rgb565(scope::TB303.trace);
/// Unlit red lens.
pub const LAMP_OFF: Rgb565 = rgb565(bass::LAMP_OFF);
/// Background for the selected control.
pub const SELECTED: Rgb565 = LAMP_OFF;
/// Peak on the dark oscilloscope glass.
pub const PEAK: Rgb565 = rgb565(bass::PEAK);

/// Silver dial with printed graduations and a dark pointer.
pub const DIAL: DialColors<Rgb565> = DialColors {
    shadow: rgb565(TB303_DIAL.shadow),
    skirt: rgb565(TB303_DIAL.skirt),
    bevel: rgb565(TB303_DIAL.bevel),
    cap: rgb565(TB303_DIAL.cap),
    tick: rgb565(TB303_DIAL.tick),
    pointer: rgb565(TB303_DIAL.pointer),
};

/// Oscilloscope background.
pub const SCOPE_BACKGROUND: Rgb565 = rgb565(scope::TB303.glass);
/// Oscilloscope grid lines.
pub const SCOPE_GRID: Rgb565 = rgb565(scope::TB303.grid);
/// Oscilloscope zero line.
pub const SCOPE_CENTER: Rgb565 = rgb565(bass::SCOPE_CENTER);
/// Oscilloscope waveform.
pub const SCOPE_TRACE: Rgb565 = rgb565(scope::TB303.trace);
