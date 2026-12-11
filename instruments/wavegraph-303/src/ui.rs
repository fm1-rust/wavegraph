//! Faceplate controls in instrument coordinates. Hosts position the faceplate,
//! read its values from the performance, and decide how to apply each live edit.

pub mod cutoff;
pub mod dial;
pub mod encoder;
pub mod rack;
pub mod resonance;
pub mod touch;

use crate::Tb303;
use wavegraph_ui::{
    ColorPair, ColorScheme, Colorable,
    palette::{TB303, TB303_DIAL, bass, scope},
};

/// The boundaries and native changes of one pointer gesture. The original
/// cutoff API uses `cutoff::Change`. A shared dial emits a voice `Message`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Gesture<V = cutoff::Change> {
    /// The pointer captured the dial. Its value has not changed.
    Begin,
    /// A live edit in the parameter's native units.
    Change(V),
    /// The pointer was released normally.
    End,
    /// The host interrupted capture, for example on focus loss.
    Cancel,
}

impl Colorable for Tb303 {
    const COLOR_SCHEME: ColorScheme = ColorScheme {
        face: TB303.body,
        surface: TB303.keys[1],
        ink: TB303.ink,
        muted: TB303_DIAL.skirt,
        accent: bass::OXIDE,
        selected: ColorPair::new(bass::LAMP_OFF, 0xFFFFFF),
        scope: scope::TB303,
        scope_center: bass::SCOPE_CENTER,
        scope_peak: bass::PEAK,
    };
}
