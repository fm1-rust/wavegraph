# WaveGraph

[![Workspace build status][workspace-build]][workspace-ci]
[![Project Chat][chat-image]][chat-link]

[![WaveGraph boot screen with pink FM-1 lettering over the green waveform](wavegraph-fm1/assets/boot-screen.png)](wavegraph-fm1/)

WaveGraph runs Pure Data-like audio patches on the FM-1, macOS, 64-bit Linux and
Windows. The engine interprets a compiled signal graph and processes frame-timed
events using caller-owned buffers. Each instrument is a separate crate. The
[instrument guide](instruments/README.md) shows how to implement one as a patch object.

Watch the [FM-1 demo on YouTube][fm1-demo] or play it in the
[browser emulator](https://wavegraph.org/fm1/). For hardware, use the
[Firmware Hub installer][fm1-hub] or download the [latest FM-1 firmware][fm1-firmware].
The [FM-1 guide](wavegraph-fm1/README.md) covers controls and build instructions.

The [desktop host](wavegraph/) plays a text patch through the system's default
output. Install it with `cargo install --locked wavegraph`, then run `wavegraph`
to play the 3389 rack with two 303s, an 808 and a 909. On Unix, the
[`wr` client](wavegraph-remote/) controls the rack from a second terminal.

[![Watch WaveGraph running on the M-VAVE FM-1][fm1-demo-thumbnail]][fm1-demo]

## Crates

| Crate | Description | Release | Documentation | Build status |
| --- | --- | --- | --- | --- |
| [`wavegraph`](wavegraph/) | Tokio desktop patch host with CPAL playback | [![crates.io][host-version]][host-crate] | [Usage](wavegraph/README.md#play-a-patch) | [![Build status][host-build]][host-ci] |
| [`wavegraph-adsr`](wavegraph-adsr/) | Sample-clocked ADSR shared by the monosynth and organ | [![crates.io][adsr-version]][adsr-crate] | [![docs.rs][adsr-docs-badge]][adsr-docs] | [![Build status][adsr-build]][adsr-ci] |
| [`wavegraph-arp`](wavegraph-arp/) | Frame-clocked MIDI arpeggiator | [![crates.io][arp-version]][arp-crate] | [![docs.rs][arp-docs-badge]][arp-docs] | [![Build status][arp-build]][arp-ci] |
| [`wavegraph-audio`](wavegraph-audio/) | Routed audio I/O for desktop hosts and the FM-1 | [![crates.io][audio-version]][audio-crate] | [![docs.rs][audio-docs-badge]][audio-docs] | [![Build status][audio-build]][audio-ci] |
| [`wavegraph-compiler`](wavegraph-compiler/) | Compile named signal connections to patch bytecode | [![crates.io][compiler-version]][compiler-crate] | [![docs.rs][compiler-docs-badge]][compiler-docs] | [![Build status][compiler-build]][compiler-ci] |
| [`wavegraph-core`](wavegraph-core/) | Patch objects, events and bytecode instructions | [![crates.io][core-version]][core-crate] | [![docs.rs][core-docs-badge]][core-docs] | [![Build status][core-build]][core-ci] |
| [`wavegraph-dsp`](wavegraph-dsp/) | DSP and bytecode interpreter | [![crates.io][dsp-version]][dsp-crate] | [![docs.rs][dsp-docs-badge]][dsp-docs] | [![Build status][dsp-build]][dsp-ci] |
| [`wavegraph-fm1`](wavegraph-fm1/) | Four-channel instrument and sequencer firmware for the FM-1 | [![Firmware release][fm1-version]][fm1-firmware] | [![controls][fm1-docs-badge]][fm1-docs] | [![Build status][fm1-build]][fm1-ci] |
| [`wavegraph-fm1-core`](wavegraph-fm1-core/) | Run your own DSP graph on CPU1 with RTICX and the FM-1 DAC on CPU0 | [![crates.io][fm1-core-version]][fm1-core-crate] | [![docs.rs][fm1-core-docs-badge]][fm1-core-docs] | [![Build status][fm1-core-build]][fm1-core-ci] |
| [`wavegraph-fx`](wavegraph-fx/) | Channel mixing and audio effects | [![crates.io][fx-version]][fx-crate] | [![docs.rs][fx-docs-badge]][fx-docs] | [![Build status][fx-build]][fx-ci] |
| [`wavegraph-lfo`](wavegraph-lfo/) | Frame-clocked modulation source with a float message outlet | [![crates.io][lfo-version]][lfo-crate] | [![docs.rs][lfo-docs-badge]][lfo-docs] | [![Build status][lfo-build]][lfo-ci] |
| [`wavegraph-remote`](wavegraph-remote/) | MIDI client and `wr` CLI for live graph discovery and control | [![crates.io][remote-version]][remote-crate] | [![docs.rs][remote-docs-badge]][remote-docs] | [![Build status][remote-build]][remote-ci] |
| [`wavegraph-sample`](wavegraph-sample/) | PCM sample types, conversions and arithmetic | [![crates.io][sample-version]][sample-crate] | [![docs.rs][sample-docs-badge]][sample-docs] | [![Build status][sample-build]][sample-ci] |

## Instruments

| Crate | Description | Release | Documentation | Build status |
| --- | --- | --- | --- | --- |
| [`wavegraph-303`](instruments/wavegraph-303/) | Roland TB-303 emulation adapted from CHOMPI x0x | [![crates.io][303-version]][303-crate] | [![docs.rs][303-docs-badge]][303-docs] | [![Build status][303-build]][303-ci] |
| [`wavegraph-808`](instruments/wavegraph-808/) | Synthesized 808 kick, snare and shared-source hats with individual outputs | [![crates.io][808-version]][808-crate] | [![docs.rs][808-docs-badge]][808-docs] | [![Build status][808-build]][808-ci] |
| [`wavegraph-909`](instruments/wavegraph-909/) | Six-voice hybrid 909 with a mono mix and individual outputs | [![crates.io][909-version]][909-crate] | [![docs.rs][909-docs-badge]][909-docs] | [![Build status][909-build]][909-ci] |
| [`wavegraph-fm`](instruments/wavegraph-fm/) | Four-voice, two-operator FM electric piano, bell and bass | [![crates.io][fm-version]][fm-crate] | [![docs.rs][fm-docs-badge]][fm-docs] | [![Build status][fm-build]][fm-ci] |
| [`wavegraph-hoover`](instruments/wavegraph-hoover/) | Four-voice PWM synth with a seven-parameter envelope and ensemble chorus | [![crates.io][hoover-version]][hoover-crate] | [![docs.rs][hoover-docs-badge]][hoover-docs] | [![Build status][hoover-build]][hoover-ci] |
| [`wavegraph-monosynth`](instruments/wavegraph-monosynth/) | Sine, triangle, sawtooth and square monosynth | [![crates.io][monosynth-version]][monosynth-crate] | [![docs.rs][monosynth-docs-badge]][monosynth-docs] | [![Build status][monosynth-build]][monosynth-ci] |
| [`wavegraph-organ`](instruments/wavegraph-organ/) | Four-voice, modeled M1-inspired house organ | [![crates.io][organ-version]][organ-crate] | [![docs.rs][organ-docs-badge]][organ-docs] | [![Build status][organ-build]][organ-ci] |
| [`wavegraph-polysynth`](instruments/wavegraph-polysynth/) | A const-generic bank of monosynth voices | [![crates.io][polysynth-version]][polysynth-crate] | [![docs.rs][polysynth-docs-badge]][polysynth-docs] | [![Build status][polysynth-build]][polysynth-ci] |
| [`wavegraph-sampler`](instruments/wavegraph-sampler/) | Mono PCM one-shots and four-voice chromatic keyboard sampling | [![crates.io][sampler-version]][sampler-crate] | [![docs.rs][sampler-docs-badge]][sampler-docs] · [Record to the FM-1 clipboard](wavegraph-fm1/README.md#sample-a-chord-into-the-clipboard) | [![Build status][sampler-build]][sampler-ci] |
| [`wavegraph-supersaw`](instruments/wavegraph-supersaw/) | JP-inspired seven-saw unison with detune and mix | [![crates.io][supersaw-version]][supersaw-crate] | [![docs.rs][supersaw-docs-badge]][supersaw-docs] | [![Build status][supersaw-build]][supersaw-ci] |
| [`wavegraph-wavetable`](instruments/wavegraph-wavetable/) | Four-voice wavetable scanning with resonant and vocal banks | [![crates.io][wavetable-version]][wavetable-crate] | [![docs.rs][wavetable-docs-badge]][wavetable-docs] | [![Build status][wavetable-build]][wavetable-ci] |

Most crates require Rust 1.88. `wavegraph-sample` supports Rust 1.85.
The desktop host, `wavegraph-audio`, `wavegraph-fm1-core` and `wavegraph-fm1`
require Rust 1.95. The DSP engine, instruments and FM-1 audio backend run
without `std` or a heap allocator. The patch compiler uses `alloc`.
To build the API documentation from a checkout, run `cargo doc --workspace --no-deps --open`.

## Patch example

The [engine example](wavegraph-dsp/README.md#rendering-a-compiled-patch) runs the
monosynth from bytecode at the FM-1 sample rate.

The [patch integration test](wavegraph-dsp/tests/patch.rs) connects two gain objects.
One cord carries audio samples and another carries gain changes. Both objects
apply each change at the same frame. The test renders the patch with `f32`
and signed 24-bit PCM.

```sh
cargo +stable test -p wavegraph-dsp --test patch --locked
```

## License

Most WaveGraph crates offer a choice of the Apache License, Version 2.0 or the
MIT License. [`wavegraph-303`](instruments/wavegraph-303/README.md#license) uses the MIT License.
See each crate’s license section for its terms and credits, including those for
bundled samples, wavetables and firmware assets.

[workspace-build]: https://github.com/fm1-rust/wavegraph/actions/workflows/workspace.yml/badge.svg?branch=main&event=push
[workspace-ci]: https://github.com/fm1-rust/wavegraph/actions/workflows/workspace.yml
[host-version]: https://img.shields.io/crates/v/wavegraph?logo=rust
[host-crate]: https://crates.io/crates/wavegraph
[host-build]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph.yml/badge.svg?branch=main&event=push
[host-ci]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph.yml
[chat-image]: https://img.shields.io/badge/discord-join_chat-blue.svg
[chat-link]: https://discord.gg/bq8NYQWzm5
[adsr-version]: https://img.shields.io/crates/v/wavegraph-adsr?logo=rust
[adsr-crate]: https://crates.io/crates/wavegraph-adsr
[adsr-docs-badge]: https://docs.rs/wavegraph-adsr/badge.svg
[adsr-docs]: https://docs.rs/wavegraph-adsr/
[adsr-build]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-adsr.yml/badge.svg?branch=main&event=push
[adsr-ci]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-adsr.yml
[arp-version]: https://img.shields.io/crates/v/wavegraph-arp?logo=rust
[arp-crate]: https://crates.io/crates/wavegraph-arp
[arp-docs-badge]: https://docs.rs/wavegraph-arp/badge.svg
[arp-docs]: https://docs.rs/wavegraph-arp/
[arp-build]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-arp.yml/badge.svg?branch=main&event=push
[arp-ci]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-arp.yml
[audio-version]: https://img.shields.io/crates/v/wavegraph-audio?logo=rust
[audio-crate]: https://crates.io/crates/wavegraph-audio
[audio-docs-badge]: https://docs.rs/wavegraph-audio/badge.svg
[audio-docs]: https://docs.rs/wavegraph-audio/
[audio-build]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-audio.yml/badge.svg?branch=main&event=push
[audio-ci]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-audio.yml
[compiler-version]: https://img.shields.io/crates/v/wavegraph-compiler?logo=rust
[compiler-crate]: https://crates.io/crates/wavegraph-compiler
[compiler-docs-badge]: https://docs.rs/wavegraph-compiler/badge.svg
[compiler-docs]: https://docs.rs/wavegraph-compiler/
[compiler-build]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-compiler.yml/badge.svg?branch=main&event=push
[compiler-ci]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-compiler.yml
[core-version]: https://img.shields.io/crates/v/wavegraph-core?logo=rust
[core-crate]: https://crates.io/crates/wavegraph-core
[core-docs-badge]: https://docs.rs/wavegraph-core/badge.svg
[core-docs]: https://docs.rs/wavegraph-core/
[core-build]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-core.yml/badge.svg?branch=main&event=push
[core-ci]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-core.yml
[dsp-build]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-dsp.yml/badge.svg?branch=main&event=push
[dsp-ci]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-dsp.yml
[dsp-version]: https://img.shields.io/crates/v/wavegraph-dsp?logo=rust
[dsp-crate]: https://crates.io/crates/wavegraph-dsp
[dsp-docs-badge]: https://docs.rs/wavegraph-dsp/badge.svg
[dsp-docs]: https://docs.rs/wavegraph-dsp/
[fm1-version]: https://img.shields.io/github/v/release/fm1-rust/wavegraph?filter=wavegraph-fm1%2Fv*&label=firmware&sort=date
[fm1-firmware]: https://github.com/fm1-rust/wavegraph/releases/latest
[fm1-hub]: https://thefirmwarehub.com/firmware/wavegraphfm1/
[fm1-demo]: https://www.youtube.com/watch?v=Igtve30bLk8
[fm1-demo-thumbnail]: https://i.ytimg.com/vi/Igtve30bLk8/hq2.jpg
[fm1-docs-badge]: https://img.shields.io/badge/docs-controls-blue
[fm1-docs]: wavegraph-fm1/README.md#controls
[fm1-build]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-fm1.yml/badge.svg?branch=main&event=push
[fm1-ci]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-fm1.yml
[fm1-core-version]: https://img.shields.io/crates/v/wavegraph-fm1-core?logo=rust
[fm1-core-crate]: https://crates.io/crates/wavegraph-fm1-core
[fm1-core-docs-badge]: https://docs.rs/wavegraph-fm1-core/badge.svg
[fm1-core-docs]: https://docs.rs/wavegraph-fm1-core/
[fm1-core-build]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-fm1-core.yml/badge.svg?branch=main&event=push
[fm1-core-ci]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-fm1-core.yml
[fx-version]: https://img.shields.io/crates/v/wavegraph-fx?logo=rust
[fx-crate]: https://crates.io/crates/wavegraph-fx
[fx-docs-badge]: https://docs.rs/wavegraph-fx/badge.svg
[fx-docs]: https://docs.rs/wavegraph-fx/
[fx-build]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-fx.yml/badge.svg?branch=main&event=push
[fx-ci]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-fx.yml
[lfo-version]: https://img.shields.io/crates/v/wavegraph-lfo?logo=rust
[lfo-crate]: https://crates.io/crates/wavegraph-lfo
[lfo-docs-badge]: https://docs.rs/wavegraph-lfo/badge.svg
[lfo-docs]: https://docs.rs/wavegraph-lfo/
[lfo-build]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-lfo.yml/badge.svg?branch=main&event=push
[lfo-ci]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-lfo.yml
[remote-version]: https://img.shields.io/crates/v/wavegraph-remote?logo=rust
[remote-crate]: https://crates.io/crates/wavegraph-remote
[remote-docs-badge]: https://docs.rs/wavegraph-remote/badge.svg
[remote-docs]: https://docs.rs/wavegraph-remote/
[remote-build]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-remote.yml/badge.svg?branch=main&event=push
[remote-ci]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-remote.yml
[sample-version]: https://img.shields.io/crates/v/wavegraph-sample?logo=rust
[sample-crate]: https://crates.io/crates/wavegraph-sample
[sample-docs-badge]: https://docs.rs/wavegraph-sample/badge.svg
[sample-docs]: https://docs.rs/wavegraph-sample/
[sample-build]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-sample.yml/badge.svg?branch=main&event=push
[sample-ci]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-sample.yml
[303-version]: https://img.shields.io/crates/v/wavegraph-303?logo=rust
[303-crate]: https://crates.io/crates/wavegraph-303
[303-docs-badge]: https://docs.rs/wavegraph-303/badge.svg
[303-docs]: https://docs.rs/wavegraph-303/
[303-build]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-303.yml/badge.svg?branch=main&event=push
[303-ci]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-303.yml
[808-version]: https://img.shields.io/crates/v/wavegraph-808?logo=rust
[808-crate]: https://crates.io/crates/wavegraph-808
[808-docs-badge]: https://docs.rs/wavegraph-808/badge.svg
[808-docs]: https://docs.rs/wavegraph-808/
[808-build]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-808.yml/badge.svg?branch=main&event=push
[808-ci]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-808.yml
[909-version]: https://img.shields.io/crates/v/wavegraph-909?logo=rust
[909-crate]: https://crates.io/crates/wavegraph-909
[909-docs-badge]: https://docs.rs/wavegraph-909/badge.svg
[909-docs]: https://docs.rs/wavegraph-909/
[909-build]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-909.yml/badge.svg?branch=main&event=push
[909-ci]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-909.yml
[fm-version]: https://img.shields.io/crates/v/wavegraph-fm?logo=rust
[fm-crate]: https://crates.io/crates/wavegraph-fm
[fm-docs-badge]: https://docs.rs/wavegraph-fm/badge.svg
[fm-docs]: https://docs.rs/wavegraph-fm/
[fm-build]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-fm.yml/badge.svg?branch=main&event=push
[fm-ci]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-fm.yml
[hoover-version]: https://img.shields.io/crates/v/wavegraph-hoover?logo=rust
[hoover-crate]: https://crates.io/crates/wavegraph-hoover
[hoover-docs-badge]: https://docs.rs/wavegraph-hoover/badge.svg
[hoover-docs]: https://docs.rs/wavegraph-hoover/
[hoover-build]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-hoover.yml/badge.svg?branch=main&event=push
[hoover-ci]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-hoover.yml
[monosynth-version]: https://img.shields.io/crates/v/wavegraph-monosynth?logo=rust
[monosynth-crate]: https://crates.io/crates/wavegraph-monosynth
[monosynth-docs-badge]: https://docs.rs/wavegraph-monosynth/badge.svg
[monosynth-docs]: https://docs.rs/wavegraph-monosynth/
[monosynth-build]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-monosynth.yml/badge.svg?branch=main&event=push
[monosynth-ci]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-monosynth.yml
[organ-version]: https://img.shields.io/crates/v/wavegraph-organ?logo=rust
[organ-crate]: https://crates.io/crates/wavegraph-organ
[organ-docs-badge]: https://docs.rs/wavegraph-organ/badge.svg
[organ-docs]: https://docs.rs/wavegraph-organ/
[organ-build]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-organ.yml/badge.svg?branch=main&event=push
[organ-ci]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-organ.yml
[polysynth-version]: https://img.shields.io/crates/v/wavegraph-polysynth?logo=rust
[polysynth-crate]: https://crates.io/crates/wavegraph-polysynth
[polysynth-docs-badge]: https://docs.rs/wavegraph-polysynth/badge.svg
[polysynth-docs]: https://docs.rs/wavegraph-polysynth/
[polysynth-build]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-polysynth.yml/badge.svg?branch=main&event=push
[polysynth-ci]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-polysynth.yml
[sampler-version]: https://img.shields.io/crates/v/wavegraph-sampler?logo=rust
[sampler-crate]: https://crates.io/crates/wavegraph-sampler
[sampler-docs-badge]: https://docs.rs/wavegraph-sampler/badge.svg
[sampler-docs]: https://docs.rs/wavegraph-sampler/
[sampler-build]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-sampler.yml/badge.svg?branch=main&event=push
[sampler-ci]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-sampler.yml
[supersaw-version]: https://img.shields.io/crates/v/wavegraph-supersaw?logo=rust
[supersaw-crate]: https://crates.io/crates/wavegraph-supersaw
[supersaw-docs-badge]: https://docs.rs/wavegraph-supersaw/badge.svg
[supersaw-docs]: https://docs.rs/wavegraph-supersaw/
[supersaw-build]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-supersaw.yml/badge.svg?branch=main&event=push
[supersaw-ci]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-supersaw.yml
[wavetable-version]: https://img.shields.io/crates/v/wavegraph-wavetable?logo=rust
[wavetable-crate]: https://crates.io/crates/wavegraph-wavetable
[wavetable-docs-badge]: https://docs.rs/wavegraph-wavetable/badge.svg
[wavetable-docs]: https://docs.rs/wavegraph-wavetable/
[wavetable-build]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-wavetable.yml/badge.svg?branch=main&event=push
[wavetable-ci]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-wavetable.yml
