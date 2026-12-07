# wavegraph-ui

[![crates.io][crate-badge]][crate]
[![docs.rs][docs-badge]][docs]
[![Build status][ci-badge]][ci]
[![Project Chat][chat-image]][chat-link]

Allocation-free instrument controls for WaveGraph. The FM-1 uses the shared
dial for its 303 faceplate and the same 17-position pointer sweep for its mixer
knobs. The rectangular `Led` draws the rim, lens and optional bright core
used by the FM-1 and WG-338 drum machines. A host supplies the panel layout,
colors and scale.

Implement `Painter` to receive filled rectangles, filled circles and line
strokes in drawing order. `Paint<P>` lets a control draw through a concrete
painter with static dispatch. The default build uses only `core`. For an
example vector backend, render the 303 dial at double size:

```sh
cargo run -p wavegraph-ui --example svg > dial.svg
```

Enable the `embedded-graphics` feature to draw into a `DrawTarget`. Pass the
current strip or clipped target to `Embedded::new`. Use `target_mut()` to
draw native labels or decorations between shared controls. The host decides
which regions need repainting and when to transfer pixels to the display.

Every `NativePainter` lends a `Surface` with the painter's color and error
types. A panel can clear the background and lay out controls using the target's
reported bounds. On the FM-1 the band reports the whole panel, so the dial
keeps its position across dirty-strip repaints. An SVG surface reports its
viewBox and also gives native code access to its writer.

Here `prepare_panel` works with either backend. The separate `draw_native`
helper asks for a `DrawTarget` so it can draw an `embedded-graphics` shape.

```rust
# #[cfg(feature = "embedded-graphics")] {
use embedded_graphics::{
    geometry::Point as EgPoint,
    mock_display::MockDisplay,
    pixelcolor::{Rgb565, RgbColor},
    prelude::{DrawTarget, Drawable, Pixel},
};
use wavegraph_ui::{Dial, DialColors, NativePainter, Paint, Point, Surface, dial_pointer, embedded::Embedded};

fn prepare_panel<P: NativePainter>(panel: &mut P, background: P::Color) -> Result<Point, P::Error> {
    let surface = panel.target_mut();
    surface.clear(background)?;
    Ok(surface.bounds().center())
}

fn draw_native<P, D, S>(panel: &mut P, shape: &S) -> Result<S::Output, P::Error>
where
    P: NativePainter<Target = D>,
    D: DrawTarget<Color = P::Color, Error = P::Error>,
    S: Drawable<Color = P::Color>,
{
    shape.draw(panel.target_mut())
}

let mut target = MockDisplay::<Rgb565>::new();
target.set_allow_overdraw(true);
let mut panel = Embedded::new(&mut target);
let dial = Dial {
    center: prepare_panel(&mut panel, Rgb565::BLACK)?,
    scale: 1,
    pointer: dial_pointer(64, 127),
    colors: DialColors {
        shadow: Rgb565::BLACK, skirt: Rgb565::BLUE, bevel: Rgb565::CYAN,
        cap: Rgb565::BLUE, tick: Rgb565::WHITE, pointer: Rgb565::WHITE,
    },
};
dial.paint(&mut panel)?;
draw_native(&mut panel, &Pixel(EgPoint::new(40, 24), Rgb565::RED))?;
# assert_eq!(target.get_pixel(EgPoint::new(40, 24)), Some(Rgb565::RED));
# }
# Ok::<(), core::convert::Infallible>(())
```

## Panel lettering

The `lettering` module exposes the same two-bit glyphs and model marks used by
the FM-1. `LEGEND`, `HEADING` and `GRID` cover printable ASCII. A glyph or
wordmark can be sampled at native size or drawn at an integer scale by passing
a rectangle callback to `Mask::draw_scaled`. The callback receives ink coverage
from 1 to 3, so an RGB565 framebuffer and a desktop renderer can each blend
with their own background.

The [packed assets and generator](assets/panel-type/) use Orbitron Bold from
[theleagueof/orbitron at 13e6a52](https://github.com/theleagueof/orbitron/tree/13e6a5222aa6818d81c9acd27edd701a2d744152).
The masks are distributed under the [SIL Open Font License](assets/panel-type/OFL.txt).
The same notice is available as `lettering::FONT_LICENSE` for use in standalone
applications.

## Oscilloscope capture

`TriggeredSweep<T, N>` collects a fixed-size window of signed samples starting
on a rising zero crossing. Pass it samples at the desired display rate. When
`push` returns a complete window, the caller can publish it to the display.
The sampler uses fixed storage and keeps running through silence or DC.

When a sweep contains more samples than the display has columns, use
`waveform_columns` to find the minimum and maximum in each column. A one-sample
drum transient is still visible after downsampling. The iterator borrows the
sweep and needs no allocation. The renderer chooses how to draw each pair.

```rust
use wavegraph_ui::waveform_columns;

let sweep = [0_i16, 24_000, 0, 0, -12_000, 0];
assert!(waveform_columns(&sweep, 2).eq([(0, 24_000), (-12_000, 0)]));
```

## License

The Rust code is licensed under either of

- [Apache License, Version 2.0][apache]
- [MIT License][mit]

at your option.

### Contribution

Unless you explicitly state otherwise, you license any contribution you
intentionally submit for inclusion in this work (as defined in the Apache-2.0
license) under both licenses above, without additional terms or conditions.

[crate-badge]: https://img.shields.io/crates/v/wavegraph-ui?logo=rust
[crate]: https://crates.io/crates/wavegraph-ui
[docs-badge]: https://docs.rs/wavegraph-ui/badge.svg
[docs]: https://docs.rs/wavegraph-ui/
[ci-badge]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-ui.yml/badge.svg?branch=main&event=push
[ci]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-ui.yml
[chat-image]: https://img.shields.io/badge/discord-join_chat-blue.svg
[chat-link]: https://discord.gg/bq8NYQWzm5
[apache]: https://github.com/fm1-rust/wavegraph/blob/main/wavegraph-ui/LICENSE-APACHE
[mit]: https://github.com/fm1-rust/wavegraph/blob/main/wavegraph-ui/LICENSE-MIT
