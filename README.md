# WaveGraph

[![WaveGraph boot screen with pink FM-1 lettering over the green waveform](wavegraph-fm1/assets/boot-screen.png)](wavegraph-fm1/)

WaveGraph runs Pure Data-like audio patches on embedded systems. The engine
interprets a compiled signal graph and processes frame-timed events using
caller-owned buffers. Each instrument is a separate crate. The
[instrument guide](instruments/README.md) shows how to implement one as a patch object.

Check out [`wavegraph-fm1`](wavegraph-fm1) for the source code to the FM-1 firmware /
application, or https://wavegraph.org for firmware releases and emulator.

## Crates

| Crate | Description | crates.io | Documentation | Build status |
| --- | --- | --- | --- | --- |
| [`wavegraph-adsr`](wavegraph-adsr/) | Sample-clocked ADSR shared by the monosynth and organ | [crates.io](https://crates.io/crates/wavegraph-adsr) | [Envelope guide](wavegraph-adsr/README.md) | [![Build status][dsp-build]][dsp-ci] |
| [`wavegraph-arp`](wavegraph-arp/) | Frame-clocked MIDI arpeggiator | [crates.io](https://crates.io/crates/wavegraph-arp) | [Arpeggiator guide](wavegraph-arp/README.md) | [![Build status][arp-build]][arp-ci] |
| [`wavegraph-audio`](wavegraph-audio/) | Routed audio I/O for macOS and the FM-1 | [crates.io](https://crates.io/crates/wavegraph-audio) | [Run the Mac synth](wavegraph-audio/README.md) | [![Build status][audio-build]][audio-ci] |
| [`wavegraph-core`](wavegraph-core/) | Patch objects, events and bytecode instructions | [crates.io](https://crates.io/crates/wavegraph-core) | [Object interface](wavegraph-core/README.md) | [![Build status][dsp-build]][dsp-ci] |
| [`wavegraph-dsp`](wavegraph-dsp/) | DSP and bytecode interpreter | [crates.io](https://crates.io/crates/wavegraph-dsp) | [Patch guide](wavegraph-dsp/README.md) | [![Build status][dsp-build]][dsp-ci] |
| [`wavegraph-fm1`](wavegraph-fm1/) | Graphical FM-1 firmware with a user interface built on top of WaveGraph | [Firmware releases](https://github.com/fm1-rust/wavegraph/releases) | [Controls and build](wavegraph-fm1/README.md) · [Swap a channel’s instrument](wavegraph-fm1/README.md#swap-the-instrument-on-one-channel) | [![Build status][fm1-build]][fm1-ci] |
| [`wavegraph-fm1-core`](wavegraph-fm1-core/) | Run your own DSP graph on CPU1 with RTICX and the FM-1 DAC on CPU0 | [crates.io](https://crates.io/crates/wavegraph-fm1-core) | [Build an app](wavegraph-fm1-core/README.md) | [![Build status][fm1-build]][fm1-ci] |
| [`wavegraph-fx`](wavegraph-fx/) | Channel mixing and audio effects | [crates.io](https://crates.io/crates/wavegraph-fx) | [Effects guide](wavegraph-fx/README.md) | [![Build status][fx-build]][fx-ci] |
| [`wavegraph-lfo`](wavegraph-lfo/) | Frame-clocked modulation source with a float message outlet | [crates.io](https://crates.io/crates/wavegraph-lfo) | [LFO guide](wavegraph-lfo/README.md) | [![Build status][lfo-build]][lfo-ci] |
| [`wavegraph-remote`](wavegraph-remote/) | Transport-independent MIDI client, live graph discovery and optional `wr` CLI | [crates.io](https://crates.io/crates/wavegraph-remote) | [Library and CLI guide](wavegraph-remote/README.md) | [![Build status][remote-build]][remote-ci] |
| [`wavegraph-sample`](wavegraph-sample/) | PCM sample types, conversions and arithmetic | [crates.io](https://crates.io/crates/wavegraph-sample) | [Sample guide](wavegraph-sample/README.md) | [![Build status][sample-build]][sample-ci] |

## Instruments

| Crate | Description | crates.io | Documentation | Build status |
| --- | --- | --- | --- | --- |
| [`wavegraph-303`](instruments/wavegraph-303/) | Roland TB-303 emulation adapted from CHOMPI x0x | [crates.io](https://crates.io/crates/wavegraph-303) | [Instrument guide](instruments/wavegraph-303/README.md) | [![Build status][303-build]][303-ci] |
| [`wavegraph-808`](instruments/wavegraph-808/) | Synthesized 808 kick, snare and shared-source hats with individual outputs | [crates.io](https://crates.io/crates/wavegraph-808) | [Instrument guide](instruments/wavegraph-808/README.md) | [![Build status][808-build]][808-ci] |
| [`wavegraph-909`](instruments/wavegraph-909/) | Six-voice hybrid 909 with a mono mix and individual outputs | [crates.io](https://crates.io/crates/wavegraph-909) | [Instrument guide](instruments/wavegraph-909/README.md) | [![Build status][909-build]][909-ci] |
| [`wavegraph-fm`](instruments/wavegraph-fm/) | Four-voice, two-operator FM electric piano, bell and bass | [crates.io](https://crates.io/crates/wavegraph-fm) | [Instrument guide](instruments/wavegraph-fm/README.md) | [![Build status][fm-build]][fm-ci] |
| [`wavegraph-hoover`](instruments/wavegraph-hoover/) | Four-voice PWM synth with a seven-parameter envelope and ensemble chorus | [crates.io](https://crates.io/crates/wavegraph-hoover) | [Instrument guide](instruments/wavegraph-hoover/README.md) | [![Build status][hoover-build]][hoover-ci] |
| [`wavegraph-monosynth`](instruments/wavegraph-monosynth/) | Sine, triangle, sawtooth and square monosynth | [crates.io](https://crates.io/crates/wavegraph-monosynth) | [Instrument guide](instruments/wavegraph-monosynth/README.md) | [![Build status][dsp-build]][dsp-ci] |
| [`wavegraph-organ`](instruments/wavegraph-organ/) | Four-voice, modeled M1-inspired house organ | [crates.io](https://crates.io/crates/wavegraph-organ) | [Instrument guide](instruments/wavegraph-organ/README.md) | [![Build status][organ-build]][organ-ci] |
| [`wavegraph-sampler`](instruments/wavegraph-sampler/) | Mono PCM one-shots and four-voice chromatic keyboard sampling | [crates.io](https://crates.io/crates/wavegraph-sampler) | [Playback guide](instruments/wavegraph-sampler/README.md) · [Record to the FM-1 clipboard](wavegraph-fm1/README.md#sample-a-chord-into-the-clipboard) | [![Build status][sampler-build]][sampler-ci] |
| [`wavegraph-supersaw`](instruments/wavegraph-supersaw/) | JP-inspired seven-saw unison with detune and mix | [crates.io](https://crates.io/crates/wavegraph-supersaw) | [Instrument guide](instruments/wavegraph-supersaw/README.md) | [![Build status][supersaw-build]][supersaw-ci] |
| [`wavegraph-wavetable`](instruments/wavegraph-wavetable/) | Four-voice wavetable scanning with resonant and vocal banks | [crates.io](https://crates.io/crates/wavegraph-wavetable) | [Instrument guide](instruments/wavegraph-wavetable/README.md) | [![Build status][wavetable-build]][wavetable-ci] |

[![Project Chat][chat-image]][chat-link]

The DSP libraries and the FM-1 audio backend support Rust 1.88 and build without `std` or a heap allocator.
To browse their API documentation locally, run `cargo doc --workspace --no-deps --open`.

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

[dsp-build]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-dsp.yml/badge.svg?branch=main&event=push
[dsp-ci]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-dsp.yml
[fx-build]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-fx.yml/badge.svg?branch=main&event=push
[fx-ci]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-fx.yml
[303-build]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-303.yml/badge.svg?branch=main&event=push
[303-ci]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-303.yml
[808-build]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-808.yml/badge.svg?branch=main&event=push
[808-ci]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-808.yml
[909-build]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-909.yml/badge.svg?branch=main&event=push
[909-ci]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-909.yml
[lfo-build]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-lfo.yml/badge.svg?branch=main&event=push
[lfo-ci]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-lfo.yml
[arp-build]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-arp.yml/badge.svg?branch=main&event=push
[arp-ci]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-arp.yml
[fm-build]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-fm.yml/badge.svg?branch=main&event=push
[fm-ci]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-fm.yml
[fm1-build]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-fm1.yml/badge.svg?branch=main&event=push
[fm1-ci]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-fm1.yml
[organ-build]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-organ.yml/badge.svg?branch=main&event=push
[organ-ci]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-organ.yml
[remote-build]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-remote.yml/badge.svg?branch=main&event=push
[remote-ci]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-remote.yml
[sample-build]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-sample.yml/badge.svg?branch=main&event=push
[sample-ci]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-sample.yml
[sampler-build]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-sampler.yml/badge.svg?branch=main&event=push
[sampler-ci]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-sampler.yml
[supersaw-build]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-supersaw.yml/badge.svg?branch=main&event=push
[supersaw-ci]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-supersaw.yml
[wavetable-build]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-wavetable.yml/badge.svg?branch=main&event=push
[wavetable-ci]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-wavetable.yml

[audio-build]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-audio.yml/badge.svg?branch=main&event=push
[audio-ci]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-audio.yml
[hoover-build]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-hoover.yml/badge.svg?branch=main&event=push
[hoover-ci]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-hoover.yml

[chat-image]: https://img.shields.io/badge/discord-join_chat-blue.svg
[chat-link]: https://discord.gg/df6wwm5Kfd
