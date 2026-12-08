# Instrument UI design

Consult [wavegraph-ui/DESIGN.md](wavegraph-ui/DESIGN.md) when making UI
design decisions in this workspace. It describes how to measure an
instrument, allocate rack space, and keep drawing and input aligned.

# Composing WaveGraph instruments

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
