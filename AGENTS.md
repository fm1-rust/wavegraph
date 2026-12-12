# WaveGraph Agent Instructions

## Instrument UI design

Consult [wavegraph-ui/DESIGN.md](wavegraph-ui/DESIGN.md) when making UI
design decisions in this workspace. It describes how to measure an
instrument, allocate rack space, and keep drawing and input aligned.

## Choosing a crate for shared code

Keep application-specific code in the application crate. `wavegraph-fm1`
owns its flash layout and panel wiring, `wg338` owns its rack layout, and
`wavegraph-dj` owns its deck workflow and controller bindings.

Upstream crates provide reusable components. Name their modules, types,
and Cargo features for the instrument, format, or operation they provide.
For example, the saved pattern format belongs in `wavegraph_patterns::bank`.
Each app decides where to store those bytes and when to exchange them.
Keep target-specific optimizations such as a `pi32v2` DSP kernel with
the operation they accelerate.

Start with the crates that need the code. Identify the behavior they
share, then put it in the most specific existing crate that owns that
behavior.

For example, chord voicing and voice allocation belong in
`wavegraph-polysynth`. If those same instruments share an oscillator
operation that also makes sense for a single voice, consider
`wavegraph-monosynth`. When a dedicated crate already owns the behavior,
use it. Shared envelope logic, for example, belongs in `wavegraph-envelopes`.

Use `wavegraph-core` sparingly. Reserve it for contracts that apply to
WaveGraph as a whole, primarily traits such as `Process` and the small
types that support them. If the only reason to put something in core is
that several crates use it, keep looking for a more specific home.

## Sharing instrument controls across hosts

The instrument crate owns a control's typed parameter, native units, range,
response curve, MIDI mapping, and encoder detents. Use those definitions
for both edits and readback. Round only at a boundary that requires discrete
values. Use `wavegraph-ui` for widget mechanics shared across instruments.
Draw and hit-test each faceplate variant from the same geometry.

Before adding a control to a host, trace how existing hosts edit the
parameter and display its sounding value. When a second host needs the same
musical rule, move the existing formula, table, or gesture to its owning
crate, switch the callers, and remove their copies in the same change.
Changing the 303 cutoff curve should require a production edit only in
`wavegraph-303`.

For a pointer gesture, capture the instrument instance and typed parameter
on press. Emit a begin event, changes in native units, and an end or cancel
event for that target. Reading the sounding value must be side-effect free.
Each host binds input, places the panel, routes edits, and decides how
gestures participate in automation, recording, and undo.

Test endpoints, rounding, and readback in the owning crate. Exercise each
host's routing and automation policy through its normal input path. For
multi-instance controls, cover two instruments on the same MIDI channel
and a change of selection during a drag.

## Wiring a rack in WGL

> Everyone's re-routing their cables. Creating paths that are crystal clear.
>
> Joe Goddard, "Electric Lines"

WaveGraph Language (WGL) describes how a rack is wired. Explain a patch
by tracing a MIDI cable from the sequencer to the instrument, then an
audio cable from the instrument's output to the input it feeds. In the
[909 note patch], MIDI note 36 triggers the kick. In the [3389 rack],
`connect drums909.kick strip1.key` sends that kick's audio to the
sidechain of the first 303's compressor. Move the source to
`drums808.kick` and the bass ducks in time with the 808.

One MIDI hub and one audio interface plugged directly into the host give
you one place to watch notes leave and one to record the sound coming
back. Keep both paths measurable even when they share a USB cable. For a
late FM-1 hit, line up the host's Note On, its arrival on the device, the
frame where the kick starts, and the attack in the host recording on a
common timeline before attributing the delay to a USB transfer or a DMA
buffer.

[909 note patch]: instruments/wavegraph-909/tr909.wg
[3389 rack]: wavegraph/patches/3389.wg

## Composing WaveGraph instruments

Build composite instruments from small voices that can also be used independently.
Before writing an oscillator, envelope, filter, noise source or sample player,
look for an existing instrument that owns that behavior. When a voice needs a
new synthesis operation, add it to the smallest component that can use it.
Keep hardware-specific tuning, transients, choke rules and mix levels in the
instrument that gives them meaning.

Describe message selection and signal connections in WGL when they are patch
wiring. Keep one source of truth for receive keys, transmit keys and their
aliases. Each instance owns its mutable DSP state. Compile fixed wiring before
rendering so a subpatch boundary adds no audio buffer, queue or task.

For embedded changes, compare the dry stems and the mix at the same sample
rate and event offsets. Check linked size and per-voice state on the target.
Identify hardware measurements, emulator results and static estimates when
reporting stack depth or render time.

## Explaining instrument DSP

Write for a reader who knows Rust and wants to learn how the instrument
works. Give each substantial model a descriptive heading reachable from the
instrument's public docs. Follow the [TB-303 diode ladder docs] as a reference.
Carry the math far enough that a reader can match the terms
of the final equation to the variables in the next lines of Rust.

Keep the instrument README short. Trace a note or strike from input to
output, including the control paths that shape what the player hears.
Link each stage to its public rustdoc, as in the [303 signal path].
Keep tuning and circuit choices with the voice. When instruments share
a DSP operation, link to the derivation on the type or function that
implements it.

For a hardware recreation, start with the original signal path. Name the
components that determine its behavior, explain how they interact, and cite
the relevant schematic page or circuit analysis. Then show how the circuit
becomes a digital model. Trace significant constants to their sources,
credit upstream implementations, and identify approximations, fits, and
choices made by ear. Say which behavior an approximation preserves and
where its agreement with the hardware is uncertain. For a measurement,
say what produced it (hardware, WaveGraph, or another model) and under
what conditions.

Put the explanation where the question arises. Introduce the model in
crate or module docs. Beside the calculation, define the quantities, units,
and saved state a reader needs to follow one update. Explain a shortcut
where it replaces a more recognizable formula. Keep these explanations in
step with the implementation.

When the sound depends on earlier events, show which state carries over
and how changing one input or its timing changes what the reader hears.
A small worked example can make that prediction testable.

Within functions and methods, group the statements that perform one
logical step. Put its explanation immediately above the group and leave a
blank line before the next step. Let names and spacing carry straightforward
operations.

[TB-303 diode ladder docs]: https://github.com/wavegraph-audio/wavegraph/pull/345
[303 signal path]: instruments/wavegraph-303/README.md#follow-a-note

## Performance Instructions

These are instructions about how to optimize the applications and their upstream
crates.

### DJ playback performance

For every change that can affect `wavegraph-dj` during playback, benchmark
the base and candidate release builds and report both results with the patch
or PR. This includes rendering, input, transport, audio, background loading
and analysis, and dependencies on those paths. Use the
[two-deck playback benchmark](wavegraph-dj/PERFORMANCE.md).

Target one fresh frame per display refresh. On the fixed 60 Hz hardware
benchmark, require at least 99% of refreshes over the run, at least 57 new
frames in every rolling 60 refreshes, and no frame held for more than two
refreshes. Each scale and run must pass independently. Report FPS, frame
intervals, missed refreshes, and any audio or input stalls. Check visual
timing against the audio transport when either path changes.

Require passing hardware runs for performance signoff before merging.
Investigate a repeatable slowdown even above the floor. Report
software-renderer or submission-only results under their own names and
mark missing hardware evidence unverified.

### Graphics rendering performance

Keep graphics CPU time proportional to what changed. On GPU-backed targets,
keep reusable artwork and buffers on the GPU. Use GPU transforms, sampling,
and compositing for repeated draws. Reuse allocations and upload only changed
data. A moving meter, scope, or playhead should update independently of the
faceplate beneath it. On embedded displays, redraw only the affected regions.
Let an idle UI sleep.

Choose retained mode for artwork that survives many frames while its position,
clip, or a small overlay changes. A stationary GPUI overview can replay cached
scene primitives beneath its playhead. For a scrolling waveform, keep bounded
strips in track coordinates and move the visible strips under the cursor.
Keep cheap, changing primitives such as the cursor itself in the frame draw.
The [graphics design notes](wavegraph-ui/DESIGN.md#keep-layout-off-the-playback-path)
describe how WG-338 applies the same split to faceplates and live controls.

During a window resize or divider drag, preserve each Scaled panel’s authored
layout. Transform its cached artwork on the GPU and use the inverse transform
for hit testing. Reflow only the Responsive groups whose constraints changed.
A cached list of vector commands still costs CPU if every resize replays every
path and glyph. Keep presenting frames and updating live controls throughout
the drag. Refresh affected artwork when its content or presentation changes,
and redraw at native resolution once the size settles.

When changing a rendering hot path, compare release builds before and after
using the same interaction, backend, and pixel density. For WG-338, exercise
continuous resizing at 1× and 2× with playback running and stopped. Check p99
CPU draw-and-submit time with --timings, frame delivery during the drag, and
final sharpness and hit-target alignment.

Give each retained layer an owner, a lifetime, and explicit invalidation rules.
Key it by the source content actually drawn and the presentation that affects
its pixels, including resolution and color. A tempo change, knob movement, or
sequencer edit should refresh only the regions that display it. Keep playback
position out of the key when it only places the artwork. For progressive
data, refresh the strips that overlap new samples and any neighbors that use
those samples at an edge.

Bound scrolling caches to the viewport and any deliberate prefetch margin.
Drop a deck's cache when its track is replaced.

Count path builds, rasterizations, or uploads alongside CPU draw and submit
time during playback and live resize. Verify that moving an overlay reuses
its backdrop and that scrolling prepares only newly exposed or changed
content. Compare settled frames at 1× and 2× and check seeks, partial
analysis, and track boundaries for stale pixels, seams, or misaligned input.
