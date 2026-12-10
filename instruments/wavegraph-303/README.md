# wavegraph-303

[![crates.io][crate-badge]][crate]
[![docs.rs][docs-badge]][docs]
[![Build status][ci-badge]][ci]
[![Project Chat][chat-image]][chat-link]

A TB-303-inspired instrument for WaveGraph, adapted from the bass voice in
[CHOMPI x0x]. It runs without a heap and supports `no_std`.

Use `Tb303::apply` to play a note or change a control, then `render` to fill
a mono `f32` buffer. Accent and slide are independent. Sliding from a held
note carries its envelopes into the next note.

```rust
use wavegraph_303::{Message, Tb303};

let mut bass = Tb303::new(48_000.0);
let mut audio = [0.0; 128];
bass.apply(Message::NoteOn { note: 36, accent: true, slide: false });
bass.render(&mut audio[..64]);
bass.apply(Message::NoteOn { note: 43, accent: false, slide: true });
bass.render(&mut audio[64..]);
# assert!(audio.iter().any(|&sample| sample != 0.0));
```

## Editable programs and automation

A `Program` stores the ten editable bass controls in voice units. A
`Performance` adds the clip and manual owners for one instrument. Send the
messages it returns to the voice at the original event frame. A controller can
read `base()` to show a retained panel edit or `effective_program()` to show
the sounding settings before LFO modulation.

Use `edit` for changes in voice units and `manual` for seven-bit controller
positions. `recall_program` accepts a user-edited program and `recall`
accepts a factory preset.

The host chooses its manual policy. `ManualPolicy::TakeOver` lets a performer
ride a knob across repeats. `ManualPolicy::RetainBase` stores the edit while
an active clip continues to sound. Preset recall replaces the underlying
program. On a clip change, `release_clip` returns control to the edited or
recalled program at its original precision.

## Faceplate controls

With the `ui` feature, `ui::rack::Layout` supplies the dial positions,
legends, hit areas, and artwork for the expanded and folded rack. The host
can cache the dial bodies and redraw each pointer from the sounding value.
`ui::encoder::cells()` supplies the compact layout and its four direct
encoder assignments.

For Cutoff, Resonance, Env Mod, and Decay, pass the instrument instance and its
sounding `Message` to `ui::dial::Drag::capture` on press. Fine drags land
between MIDI values. Cutoff follows the frequency sweep in Hz. Resonance spans
0 to 1, Env Mod spans 0 to 6 octaves (CC12), and Decay spans 50 ms to 2 s (CC75).
Each change carries the captured parameter address and a native voice message.
Release and cancellation are separate events. The host chooses how to apply
and group edits. The four direct encoders use 43 cutoff detents, whole
percentage points of resonance, semitones of Env Mod, and 10 ms steps of Decay.
Automation readback only moves the indicator.

## Factory sounds

The FM-1's seven factory bass sounds are available through `PresetBank`.
A host can browse and recall a sound without knowing the instrument's
parameter layout. This example works with any instrument that implements the trait.

```rust
use wavegraph_303::Tb303;
use wavegraph_core::{Preset, PresetBank};

fn recall_named<B: PresetBank + ?Sized>(instrument: &mut B, name: &str) -> bool {
    let Some(preset) = instrument.presets().iter().find(|p| p.name() == name).cloned() else {
        return false;
    };
    instrument.load_preset(preset);
    true
}

let mut bass = Tb303::new(44_100.);
assert!(bass.presets().iter().all(|p| !p.description().is_empty()));
assert!(recall_named(&mut bass, "PUMP PANEL"));
assert_eq!(bass.params.cutoff_hz, 500.);
assert_eq!(bass.overdrive(), 24. / 36.);
```

Recall changes the voice controls at the current frame and preserves held notes.
Enable the `rack-presets` feature to read the matching inserts, sends, and Beat FX
from `FactoryPreset::rack()`. The host owns the signal connections and effects buffers.

## Playing a patch

`Tb303` implements WaveGraph's `Process` trait with one message inlet and
one mono signal outlet. Events take effect before the addressed frame, in
delivery order. A note-off releases only the current note. This patch slides
up a fifth at frame 53 and renders directly to the FM-1's signed 24-bit PCM
format. An `f32` patch can use the same messages.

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
by default). `FilterDriveDb` ranges from stock level (0 dB) to +36 dB. It drives
the oscillator signal into the resonant filter as in the [Devil Fish manual].
The filter-input drive is independent of `Message::Overdrive`.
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
both the clean tap and the overdrive input, ahead of the final output trim.
`Message::Reset` clears its filter history and retains the selected position.

## Integrated post-VCA overdrive

`Message::Overdrive(amount)` controls the mono overdrive after the Muffler,
with an amount in `0.0..=1.0`. It defaults to zero. Zero returns to exact dry
bypass; enabling, disabling, and changing the amount slew over 64 samples.
`Tb303::overdrive()` returns the retained amount. A bipolar
`Message::Modulate(Destination::Overdrive, offset)` temporarily offsets that
amount without changing it or the filter-input drive.

The compact model has a 330 Hz pre-drive high-pass, one symmetric bounded
polynomial clip, a 1.8 kHz tone low-pass, and 110 Hz output coupling that removes
DC. Its quadratic gain range was calibrated against dry 303 phrases and the
earlier two-stage overdrive, retaining bass tightening and strong midrange drive
with three filter states. It does not create sound when enabled on silence.
The sample operation is inlined into the voice's output, without a second audio
pass or temporary sample buffer.

This is an original musical model, not an emulation of individual transistors,
a measured pedal, or Roland's TB-03 firmware. The fixed gain, frequency response,
and level calibration are our choices. Processing runs at the native sample
rate; the tone filter reduces bright clipping products but does not eliminate aliasing.

The overdrive uses a fixed reference level for the native voice's internal headroom.
`with_output_gain` attenuates **after** the overdrive, so reserving mixing
headroom does not change its distortion. `Message::Reset` clears both voice and
overdrive history while retaining their controls. Idle suspension lets audible
filter tails decay before sleeping. Settled bypass returns the original voice
samples without running the overdrive filters or clipping curve.

## Envelope preview and plate reverb

`envelopes::Envelopes` runs the voice's filter, accent and amplitude envelopes
for a display. Send it gate events, then call `advance(&params, frames)` to
read the cutoff in Hz, accent sweep in octaves and VCA gain.

`reverb::Reverb` borrows a delay buffer from the caller. Its `process_add`
method adds a stereo plate return to an existing mix.

## License

This crate is licensed under the [MIT License][license].

### Credits

The bass voice and plate reverb are adapted from [theotherson's CHOMPI x0x
DSP source][upstream-dsp]. The [MIT license notice][license] credits CHOMPI Club.

[CHOMPI x0x]: https://github.com/theotherson/chompi-x0x
[upstream-dsp]: https://github.com/theotherson/chompi-x0x/tree/40ec807728d4f5fbc9324d1bf41f76fb75f58854/code/src/x0x
[license]: https://github.com/wavegraph-audio/wavegraph/blob/main/instruments/wavegraph-303/LICENSE
[crate-badge]: https://img.shields.io/crates/v/wavegraph-303?logo=rust
[crate]: https://crates.io/crates/wavegraph-303
[docs-badge]: https://docs.rs/wavegraph-303/badge.svg
[docs]: https://docs.rs/wavegraph-303/
[ci-badge]: https://github.com/wavegraph-audio/wavegraph/actions/workflows/wavegraph-303.yml/badge.svg?branch=main&event=push
[ci]: https://github.com/wavegraph-audio/wavegraph/actions/workflows/wavegraph-303.yml
[chat-image]: https://img.shields.io/badge/discord-join_chat-blue.svg
[chat-link]: https://discord.gg/bq8NYQWzm5
