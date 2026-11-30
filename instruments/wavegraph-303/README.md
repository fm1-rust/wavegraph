# wavegraph-303

[![Project Chat][chat-image]][chat-link]

A heapless, `no_std` WaveGraph instrument based on the CHOMPI x0x bass voice.
`Tb303` has one message inlet and one mono signal outlet. Notes carry accent
and slide independently. A slide from an open gate preserves the envelopes,
and a note-off releases only the current note. Notes and panel changes take
effect immediately before their addressed frame, in delivery order.

## Playing a patch

This patch plays an accented note and then slides up a fifth at frame 53.
It renders directly to the FM-1's signed 24-bit PCM format. An `f32` patch
can use the same instrument and messages.

```rust
use wavegraph_dsp::{Event, Process, bytecode::Program, dsp::Software};
use wavegraph_303::{Message, Tb303};
use wavegraph_sample::I24;

let mut bass = Tb303::new(24_000_000.0 / 544.0);
let program = Program::<1>::decode(&[1, 1, 0, 0, 1])?; // Call object 0 -> bus 0.
let mut objects: [&mut dyn Process<Message, I24>; 1] = [&mut bass];
let mut patch = program.bind(&mut objects)?;
let notes = [
    Event { frame: 0, port: 0, message: Message::NoteOn { note: 36, accent: true, slide: false } },
    Event { frame: 53, port: 0, message: Message::NoteOn { note: 43, accent: false, slide: true } },
];
let mut buses = [[I24::default(); 128]; 1];
patch.render(&mut Software, &mut buses, &[&notes], |_, e| Err(e))?;
# assert!(buses[0].iter().any(|s| s.inner() != 0));
# Ok::<(), wavegraph_dsp::bytecode::Error>(())
```

Set `Tb303::params` before binding to customize the voice calibration. During
playback, messages such as `Message::CutoffHz` and `Message::Resonance` change
individual controls. `AttackSeconds` sets the VCA attack time constant (1.5 ms
by default). `OverdriveDb` ranges from stock level (0 dB) to +36 dB. It drives
the oscillator signal into the resonant filter as in the [Devil Fish manual].
This legacy filter-input drive remains independent of `Message::PedalDrive`.
Floating-point output preserves its headroom and PCM output saturates at the
signed 24-bit limits.

[Devil Fish manual]: https://www.firstpr.com.au/rwi/dfish/Devil-Fish-Manual.pdf

## Muffler

`Message::Muffler(Muffler::One)` rounds the strongest VCA peaks. Switch to
`Muffler::Two` for a lower threshold and a firmer buzz on accents. Both settings
pass quiet notes at unity. A 145 Hz one-pole crossover carries the low end
around the clipper. Its frequency and the two knees were tuned on the WaveGraph
voice. The [Devil Fish manual], p. 6, describes the behavior that inspired them.

The Muffler starts at `Muffler::Off`. The switch fades between positions over
64 samples. Settled Off passes the original samples exactly. The Muffler feeds
both the clean tap and the pedal input, ahead of the final output trim.
`Message::Reset` clears its filter history and retains the selected position.

## Integrated post-VCA overdrive

`Message::PedalDrive(amount)` controls the mono overdrive after the Muffler,
with an amount in `0.0..=1.0`. It defaults to zero. Zero returns to exact dry
bypass; enabling, disabling, and changing the amount slew over 64 samples.
`Tb303::pedal_drive()` returns the retained amount. A bipolar
`Message::Modulate(Destination::PedalDrive, offset)` temporarily offsets that
amount without changing it or the filter-input drive.

The compact model has a 330 Hz pre-drive high-pass, one symmetric bounded
polynomial clip, a 1.8 kHz tone low-pass, and 110 Hz output coupling that removes
DC. Its quadratic gain range was calibrated against dry 303 phrases and the
earlier two-stage pedal, retaining bass tightening and strong midrange drive
with three filter states. It does not create sound when enabled on silence.
The sample operation is inlined into the voice's output, without a second audio
pass or temporary sample buffer.

This is an original musical model, not an emulation of individual transistors,
a measured pedal, or Roland's TB-03 firmware. The fixed gain, frequency response,
and level calibration are our choices. Processing runs at the native sample
rate; the tone filter reduces bright clipping products but does not eliminate aliasing.
The existing CHOMPI `Drive` API below is unchanged and remains a separate model.

The pedal uses a fixed reference level for the native voice's internal headroom.
`with_output_gain` still attenuates **after** the pedal, so reserving mixing
headroom does not change its distortion. `Message::Reset` clears both voice and
pedal history while retaining their controls. Idle suspension lets audible pedal
filter tails decay before sleeping. Settled bypass returns the original voice
samples without running the overdrive filters or clipping curve.

## Standalone voice and effects

`Envelopes` runs the same filter, accent and VCA control signals as the voice.
For a silent preview, send it gate events and call `advance(&params, frames)`
to read the ladder cutoff in Hz, the accent contribution in octaves and the VCA
gain. Consecutive accents keep the charge in the sweep between gate events.

`Voice::render_add` adds to a mono slice. `Drive::process` applies
CHOMPI's post-VCA, pedal-style overdrive in place, using only its own filter
history. Each bassline can own a separate voice and drive.

```rust
use wavegraph_303::{Drive, Voice, VoiceParams};

let rate = 48_000.0;
let mut voice = Voice::new(rate);
let mut drive = Drive::new(rate);
let params = VoiceParams::default();
let mut block = [0.0; 128];

voice.note_on(36, true, false);
voice.render_add(&params, &mut block[..53]);
voice.note_on(43, false, true); // Glide with the gate still open.
voice.render_add(&params, &mut block[53..]);
drive.process(0.65, &mut block);
```

`Effects` includes the same drive, bit crusher, chorus/flanger, and stereo tape
delay. `Reverb` adds its wet return to an existing stereo block. Both borrow
their delay storage from the caller. `DrumFx` and `Compressor` work in place.

## Timing and math

Split blocks at note or control changes. Panel controls take effect at the
start of each call. The voice advances the ladder twice per output frame and
updates its four cutoff coefficients every fourth frame, carrying that phase
across blocks. A legato slide carries the envelopes across notes. The post-VCA `Drive` at
or below 0.005 bypasses the signal and freezes its filter history.

The default build uses `micromath`'s floor for pitch and quantization and its
exponential for envelope and filter coefficients.
Computing `1 - exp(-1/(τ·fs))` in that order preserves the upstream envelope
rounding. The voice computes its sample-rate-only coefficients at construction.
The filter uses a small logarithm series for the cutoff and a rational
approximation for tangent over its clamped range of 0 to 0.45π.

In six FM-1 emulator measurements, a voice took 126–131k target instructions
per 256 frames. The same slice-based voice using the reference tangent took
492–499k before replacing its remaining `libm` calls. Across 25,425 frames
at four rates, the maximum absolute difference from the mechanical translation
was 2.69e-7 dry and 1.16e-6 after drive, in units of digital full scale.
The release tail ended on the same frame in the sample-by-sample tests.

## Translation

Enable the Cargo feature `raw` to use the original pointer-based API from
PR #12. It preserves the mechanical translation and its Rust `libm` math.
`cargo test -p wavegraph-303 --features raw` checks the slice API against it.
The commands below reproduce `raw.rs`.

[Cpp2Rust at `67b0ea9`](https://github.com/Cpp2Rust/cpp2rust/tree/67b0ea91f5aa7d45ecac74ebb741a9f933914c2c)
translated one C++17 file including `voice.h` and `fx.h`, both of which include
`dsp.h`. The input is available in the
[original WaveGraph import](https://github.com/fm1-rust/wavegraph/tree/f23c3eeec5559ee31fd46d13b9afd58bf4d5cf4c/wavegraph-303/src)
and [upstream CHOMPI source](https://github.com/theotherson/chompi-x0x/tree/40ec807728d4f5fbc9324d1bf41f76fb75f58854/code/src/x0x).
The CHOMPI board firmware, UI, drum synthesizers and sequencer were outside this translation.

The `unsafe` model preserves inline DSP state and pointer-based buffer interfaces.
The freestanding pass maps nine C math functions to `libm`, emits Rust constants
for C++ `constexpr` data, and replaces the translator's runtime support for
integer increments, decrements and one reverb initialization closure. The
crate builds without a heap or C++ compiler.

To regenerate from the workspace root, set `CPP2RUST` to the absolute path of
the built translator. The following commands recover the headers from Git.

```sh
work=$(mktemp -d)
git archive f23c3eeec5559ee31fd46d13b9afd58bf4d5cf4c:wavegraph-303/src/x0x \
    voice.h fx.h dsp.h | tar -x -C "$work"
printf '%s\n' '#include "voice.h"' '#include "fx.h"' > "$work/model.cpp"
(cd "$work" && "$CPP2RUST" --model=unsafe --file=model.cpp \
    --cxxflags=-std=c++17 --cxxflags="-I$work" -o=model.rs)
python3 instruments/wavegraph-303/tools/freestanding.py < "$work/model.rs" > instruments/wavegraph-303/src/raw.rs
rustfmt +1.100.0 --edition 2024 instruments/wavegraph-303/src/raw.rs
```

The intermediate `model.rs` had SHA-256
`841fcdbabfed5412ce10341f9eae00402e2c68036f65c56bb914c87f6cc4e211` with
Clang 23.1.6 on x86-64 Linux. The original MIT notice is in
[LICENSE](https://github.com/fm1-rust/wavegraph/blob/f23c3eeec5559ee31fd46d13b9afd58bf4d5cf4c/wavegraph-303/LICENSE).

[chat-image]: https://img.shields.io/badge/discord-join_chat-blue.svg
[chat-link]: https://discord.gg/df6wwm5Kfd
