//! RGB565 colors for the WaveGraph 303 faceplate and oscilloscope.

use embedded_graphics::pixelcolor::Rgb565;

/// Silver faceplate.
pub const METAL: Rgb565 = Rgb565::new(27, 54, 27);
/// Darker silver for inset surfaces.
pub const SURFACE: Rgb565 = Rgb565::new(23, 47, 23);
/// Dark ink on metal, also used for the readout background.
pub const GRAPHITE: Rgb565 = Rgb565::new(4, 8, 4);
/// Dial shadows, bevels, and scale marks.
pub const SHADOW: Rgb565 = Rgb565::new(9, 19, 10);
/// Oxide-red legends and encoder outlines.
pub const OXIDE: Rgb565 = Rgb565::new(17, 6, 3);
/// Ivory dial pointers and switch actuators.
pub const IVORY: Rgb565 = Rgb565::new(30, 60, 29);
/// Lit readout digits and highlights.
pub const LAMP: Rgb565 = Rgb565::new(31, 27, 12);
/// Background for the selected control.
pub const SELECTED: Rgb565 = Rgb565::new(17, 3, 2);
/// Peak indicator.
pub const PEAK: Rgb565 = Rgb565::new(22, 8, 4);

/// Oscilloscope background.
pub const SCOPE_BACKGROUND: Rgb565 = Rgb565::new(24, 49, 24);
/// Oscilloscope grid lines.
pub const SCOPE_GRID: Rgb565 = Rgb565::new(21, 43, 21);
/// Oscilloscope zero line.
pub const SCOPE_CENTER: Rgb565 = Rgb565::new(17, 35, 17);
/// Oscilloscope waveform.
pub const SCOPE_TRACE: Rgb565 = Rgb565::new(9, 10, 7);
