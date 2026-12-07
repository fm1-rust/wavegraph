# Designing a WaveGraph instrument

Start with the control a producer will reach for while the instrument is
playing. On a 303 that might be cutoff. It should still be easy to find in
a folded rack, on a phone held sideways, or beside a sixteen-step editor
on a large display. Give those views one instrument state and as many
presentations as the instrument needs.

## Give the instrument a face

Use Ableton Live's brutalist minimalism as the foundation. Draw clean vector
shapes, group controls by musical function, and make a playing step easy to
pick out at a glance. Borrow the playful hardware identity of Propellerhead's
ReBirth and Reason. A silver faceplate, a familiar knob order and red step
lights can carry the character of a 303 even after its keyboard folds away.
Skip literal flourishes such as animated patch cables. **When in doubt, favor
color.** [1, 2]

Live's Device View and Reason's rack both let a producer fold a device to
make room for another. In WaveGraph, decide which actions still belong on the
strip. A pattern selector and a cutoff knob can be enough to play a bass
line while a different instrument has the full editor. Folding is a change
of presentation. Playback and parameter values carry through it. [1, 3]

## Choose what fits

The host supplies a rectangle in logical units. Size the instrument for that
rectangle, which might be a rack row, the usable area inside a phone's safe
insets, or a fixed hardware display. A dirty strip on the FM-1 is a painting
region within the panel. The full panel still determines the layout.

Declare each role with `Presentation::new(role, min_width, min_height)`.
Set the minima from readable labels and usable input targets. Put roles in
preference order. `select_presentation` returns the first role that fits
**both** dimensions. If none fits, the host can offer a smaller control group
or navigation to an editor. A child group can make the same decision inside
its own rectangle.

For example, the responsive 303 example shows two dials in an 844 × 44
strip, four in a 390 × 844 portrait panel, and six in an 844 × 390
landscape editor. All three use the same parameter identifiers. Rotating
the display gives the player access to more knobs while a gesture on cutoff
still reaches the same parameter.

## Allocate the whole window

Flutter describes how constraints flow from a parent to its children and the
parent places them. SwiftUI's `ViewThatFits` tries presentations in preference
order. Linebender's Xilem/Masonry flex layout establishes each child's starting
size and distributes spare space by weight. WaveGraph takes one further
step. **A successful row or column covers the entire assigned axis.** [4, 5, 6]

Use `layout::arrange` for either axis. Declare what belongs in each track and
let the resolver calculate its edges.

1. Reserve minima first. Use `Track::fixed` for controls or gaps with a
   known extent, `Track::flex` for a minimum that can grow, and
   `Track::foldable` for an editor with compact and expanded sizes.
2. Offer expansion to the preferred track first, then to the others in
   declaration order. The preferred index changes who gets first claim,
   while the visual order stays the same. Store a manual fold as a user
   preference and declare a fixed strip until the producer opens it again.
3. Declare shared chrome with `Track::header`. Two drum grids can reference
   the same ruler by track index. Opening either grid pays for it once.
   With both grids folded, its extent is zero.
4. Assign surplus with `Growth::new(priority, weight)`. Only the highest
   eligible priority with positive weight grows. Within it, a weight of two
   gets twice the extra space of a weight of one. A compact foldable track
   keeps its strip size. Give the all-folded layout a flexible receiver,
   such as a scope.
5. Use the returned `Slot` boundaries directly. Each end is the next start,
   and the last end is the parent's extent, even at fractional display
   scales. If the minima exceed the budget or surplus has nowhere to go,
   `arrange` returns `None`. Choose another presentation or revise the
   declaration so every supported size has a layout.

In this sequencer, the scope uses the height released by folding the step
editor. The editor needs 100 units to open, including the ruler and the
scope's minimum.

```rust
use wavegraph_ui::layout::{Growth, Track, arrange};

let rows = [
    Track::header(12),
    Track::foldable(24, 72, Growth::new(1, 1), Some(0)),
    Track::flex(16, Growth::new(0, 1)),
];

let [ruler, steps, scope] = arrange(99.5, &rows, None).expect("compact editor fits");
assert!(!steps.expanded);
assert_eq!([ruler.extent(), steps.extent(), scope.extent()], [0., 24., 75.5]);

let [ruler, steps, scope] = arrange(120., &rows, None).expect("expanded editor fits");
assert!(steps.expanded);
assert_eq!([ruler.extent(), steps.extent(), scope.extent()], [12., 92., 16.]);
```

In WG-338, extra width goes to the sequencer between the fixed controls and
the pattern bank. Extra height goes first to open drum lanes, with each grid
weighted by its lane count. Fold both drums and the open 303s gain room for
their keyboards, steps and scopes. Fold all four tracks and the master scope
takes the space below the strips. Another instrument can choose a different
use for that space by changing its declarations.

## Keep layout off the playback path

Resolve geometry when the allocation, available roles or fold preference
changes. The resolver makes linear passes over fixed-size arrays, requires
only `core`, and performs no heap allocation. A host with physical encoders
can choose its presentation once and keep the controls aligned with them.

Cache the resolved spans. Paint from them and use the inverse of the same
`PanelTransform` for pointer input. In WG-338, the GPU reuses the faceplate
while playheads, meters and scopes follow snapshots from the audio engine.
A transport tick needs fresh playback data. It can reuse the existing layout.

Use `Painter` for common controls and `PathPainter` for custom vector outlines.
Moves, lines, quadratic and cubic curves, and closes map to Pathfinder's
`Path2D`, Linebender's `kurbo::PathEl`, and SVG paths. That lets a desktop GPU
or an SVG backend paint the same geometry. Each host owns clipping, caching
and frame scheduling. [7, 8, 9]

## Examples and sources

- [Responsive 303](examples/responsive_303.rs) shows role selection and stable
  control bindings. Run `cargo run -p wavegraph-ui --example responsive_303 -- 390 844`
  from the repository to write a portrait panel as SVG.
- [WG-338 rack layout](../wg338/src/panel/layout.rs) shows both axes of a
  playable rack. The [layout tests](tests/linear_layout.rs) exercise folding,
  shared headers, weighted growth and fractional boundaries.

1. Ableton, [Working with Instruments and Effects](https://www.ableton.com/en/live-manual/12/working-with-instruments-and-effects/).
2. Reason Studios, [the origins of ReBirth and Reason](https://www.reasonstudios.com/about).
3. Reason Operation Manual, [Working with the Rack](https://docs.reasonstudios.com/reason13/working-with-the-rack).
4. Flutter, [Understanding constraints](https://docs.flutter.dev/ui/layout/constraints).
5. Apple, [SwiftUI ViewThatFits](https://developer.apple.com/documentation/swiftui/viewthatfits).
6. Linebender, [Xilem/Masonry flex layout](https://docs.rs/xilem_masonry/latest/xilem_masonry/view/fn.flex.html).
7. Pathfinder, [Canvas and Path2D](https://docs.rs/pathfinder_canvas/latest/pathfinder_canvas/).
8. Linebender, [Kurbo path elements](https://docs.rs/kurbo/latest/kurbo/enum.PathEl.html).
9. W3C, [SVG 2 paths](https://www.w3.org/TR/SVG2/paths.html).
