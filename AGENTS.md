# WaveGraph Agent Instructions

## Instrument UI design

Consult [wavegraph-ui/DESIGN.md](wavegraph-ui/DESIGN.md) when making UI
design decisions in this workspace. It describes how to measure an
instrument, allocate rack space, and keep drawing and input aligned.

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

## Choosing a crate for shared code

Start with the crates that need the code. Identify the behavior they
share, then put it in the most specific existing crate that owns that
behavior.

For example, chord voicing and voice allocation belong in
`wavegraph-polysynth`. If those same instruments share an oscillator
operation that also makes sense for a single voice, consider
`wavegraph-monosynth`. When a dedicated crate already owns the behavior,
use it. Shared envelope logic, for example, belongs in `wavegraph-envelope`.

Use `wavegraph-core` sparingly. Reserve it for contracts that apply to
WaveGraph as a whole, primarily traits such as `Process` and the small
types that support them. If the only reason to put something in core is
that several crates use it, keep looking for a more specific home.

## Graphics rendering performance

Keep graphics CPU time proportional to what changed. On GPU-backed targets,
keep reusable artwork and buffers on the GPU. Use GPU transforms, sampling,
and compositing for repeated draws. Reuse allocations and upload only changed
data. A moving meter, scope, or playhead should update independently of the
faceplate beneath it. On embedded displays, redraw only the affected regions.
Let an idle UI sleep.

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

Give each retained layer explicit invalidation rules. A tempo change, knob
movement, or sequencer edit should refresh only the regions that display it.
When changing those rules, measure CPU draw and submit time during playback and
live resize, and compare settled frames at 1× and 2× to catch stale controls or
blurred artwork.
