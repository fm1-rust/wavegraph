# wavegraph-organ

[![crates.io][crate-badge]][crate]
[![docs.rs][docs-badge]][docs]
[![Build status][ci-badge]][ci]
[![Project Chat][chat-image]][chat-link]

A four-voice, heapless, `no_std` house organ for WaveGraph, **inspired by** the
Korg M1's Organ 2 factory preset (#17). This is an **original approximation**:
the M1 used PCM multisounds and proprietary program/effects data. No Korg
samples, ROM data, or firmware are bundled or required.

The DSP offers two switchable oscillator recipes: House uses approximate 1:3:6
harmonic ratios (from additive/FM community attempts). Analog follows a
published subtractive recipe: triangle/saw bass, triangle two octaves above,
and square three octaves above, in a 1:4:8 frequency ratio.
Both include a decaying key transient. The output is dry. The
four-voice ceiling avoids dynamic allocation, bounds the rendering cost, and
leaves headroom when used beside the TB-303 and monosynth.

## Controls

| Message | Effect | Initial setting |
| --- | --- | --- |
| `Voicing(House/Analog)` | Select harmonic model (ALGORITHM on FM-1) | House |
| `Tone(0..=127)` | Upper harmonic / brightness | 80 |
| `Percussion(0..=127)` | Attack click / punch | 44 |
| `DecayMs(5..=500)` | How long the click lasts | 70 ms |
| `VcaEnvelope(Adsr)` | Per-voice attack, decay, sustain and release | 2 ms, 100 ms, 100%, 55 ms |
| `ReleaseMs(0..=1000)` | Change only the VCA release | 55 ms |

Each note starts its own amplitude envelope. The key click has its own decay
inside that envelope. At full sustain, VCA decay has no audible effect.
Lower sustain to hear it. Edits apply to held notes and release tails at the
event frame. Re-striking a pitch starts its oscillator, click and VCA together.

The original M1 offers attack level, a decay breakpoint and a timed slope
from that breakpoint to sustain. In Korg's factory program I17, Organ 2,
the active oscillator's attack, breakpoint and sustain levels are all 99.
Attack time is 0, decay and slope times are 99, and release time is 4 on
Korg's 0–99 scale. A full-sustain
ADSR therefore captures the held amplifier contour. WaveGraph retains its
own 2 ms attack and 55 ms release. [M1 owner's manual, F4-1 and MIDI Table 1][m1-manual] ·
[Factory preload, program I17][m1-preload]

For house bass riffs, use short release, moderate punch, and a dry output. For
bright chord stabs, raise tone and release; chorus/reverb can be added *after*
the instrument so the bass doesn't get cloudy. The M1 organ was famously used
as a bassline/riff sound in StoneBridge's remix of Robin S's *Show Me Love*.

## Process API

One message inlet and one mono signal outlet, supporting signed 24-bit PCM
(`wavegraph_sample::I24`) and `f32`. Messages are applied immediately before
the given frame. Note-on for a sounding pitch retriggers that pitch; zero
velocity means note-off. When all four slots are in use, the oldest released
voice is reused first, otherwise the oldest held note is stolen. Late note-offs
for stolen notes are ignored. `AllNotesOff` keeps release tails, `Reset` kills
all voices. The instrument is allocation-free even during note stealing.

```rust
use wavegraph_core::{Event, Process, ProcessContext};
use wavegraph_organ::{Organ, Message};
use wavegraph_sample::I24;

let mut organ = Organ::new(24_000_000, 544).expect("FM-1 audio clock");
let chord = [60, 64, 67].map(|note| Event {
    frame: 0, port: 0, message: Message::NoteOn { note, velocity: 110 }
});
let mut samples = [I24::default(); 128];
organ.process(&mut ProcessContext {
    frames: samples.len(), inputs: &[], outputs: &mut [&mut samples],
    events: &chord, emit: &mut Err,
});
assert_eq!(organ.active_voices(), 3);
```

## Performance and limitations

The four voices share one set of ADSR timings. Each advances its own gain
per sample. The key transient uses fixed-point arithmetic, and the oscillators
and mixer use integers and a 65-entry sine table. Rendering allocates nothing.
An approximate sine plus triangle harmonic model cannot null against the M1
PCM sound, particularly across the original keyboard's multisample zones.
The transient and Analog's upper square wave are not bandlimited; higher
registers can alias even though upper harmonics above Nyquist are suppressed.
Benchmark on FM-1 before adding chorus or effects.

## Research

- [StoneBridge interview on how he found preset 17](https://funktasy.com/exclusive-interviews/stonebridge/)
- [Korg's description of the M1 PCM engine](https://www.korg.com/us/products/software/kc_m1/)
- [Future Music's M1-style organ synthesis walkthrough](https://www.musicradar.com/tuition/tech/how-to-create-a-korg-m1-style-organ-bass-sound-642650)
- [Measured M1 plugin comparison and Surge XT recreation](https://www.reddit.com/r/synthrecipes/comments/18erzix/)
- [Independent 1:3:6 harmonic patch recipe](https://www.reddit.com/r/synthrecipes/comments/1rew8uf/korg_m1_organ_2_preset_creating_on_sylenth_1/)
- [MusicRadar on house-specific M1 production](https://www.musicradar.com/news/how-to-create-classic-house-sounds-with-the-korg-m1-and-when-to-use-them)

## License

The Rust code is licensed under either of

- [Apache License, Version 2.0][apache]
- [MIT License][mit]

at your option.

The sine lookup was adapted from `wavegraph-monosynth` and retains the
FM-1 Rust Developers' [MIT notice][mit].

### Contribution

Unless you explicitly state otherwise, you license any contribution you
intentionally submit for inclusion in this work (as defined in the Apache-2.0
license) under both licenses above, without additional terms or conditions.

[m1-manual]: https://cdn.korg.com/us/support/download/files/e223761dc7dee38a7c3c76983ddf2ea1.pdf
[m1-preload]: https://www.korg.com/us/support/download/software/1/139/3374/

[crate-badge]: https://img.shields.io/crates/v/wavegraph-organ?logo=rust
[crate]: https://crates.io/crates/wavegraph-organ
[docs-badge]: https://docs.rs/wavegraph-organ/badge.svg
[docs]: https://docs.rs/wavegraph-organ/
[ci-badge]: https://github.com/wavegraph-audio/wavegraph/actions/workflows/wavegraph-organ.yml/badge.svg?branch=main&event=push
[ci]: https://github.com/wavegraph-audio/wavegraph/actions/workflows/wavegraph-organ.yml
[chat-image]: https://img.shields.io/badge/discord-join_chat-blue.svg
[chat-link]: https://discord.gg/bq8NYQWzm5
[apache]: https://github.com/wavegraph-audio/wavegraph/blob/main/instruments/wavegraph-organ/LICENSE-APACHE
[mit]: https://github.com/wavegraph-audio/wavegraph/blob/main/instruments/wavegraph-organ/LICENSE-MIT
