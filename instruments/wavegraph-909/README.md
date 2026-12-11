# wavegraph-909

[![crates.io][crate-badge]][crate]
[![docs.rs][docs-badge]][docs]
[![Build status][ci-badge]][ci]
[![Project Chat][chat-image]][chat-link]

A six-voice TR-909-style percussion group. `Tr909` combines a modeled kick,
snare and hand clap with three [one-shot PCM cymbals](https://docs.rs/wavegraph-sampler/). Pass
`Samples::X0XPROC1` for the bundled 44.1 kHz kit, or supply your own mono
s16le cymbals. `Tr909::with_sample_rate` accepts a rational graph clock, such
as 24,000,000 / 544 on the FM-1. Supply clips at that rate for native-pitch
playback. An empty slice mutes that cymbal. To use packed clips, pass the
closed hat, open hat and ride as three `Sampler` voices to `Tr909::with_cymbals`.

Send a `Voice` to message inlet 0. A strike retriggers that voice on the
addressed frame. The hats choke each other. Simultaneous open and closed
strikes select the open hat, following the [ReBirth 909][rebirth]. The ride
keeps ringing across hat strikes. Roland's [service notes][service] describe the
original cymbal recordings and the analog circuits that shaped their envelopes.
An individual-output capture includes that shaping at its recorded settings.

| Signal outlet | Audio |
| --- | --- |
| 0 | Mono mix at unity gain, saturated after summing all voices |
| 1 | Kick |
| 2 | Snare |
| 3 | Hand clap |
| 4 | Closed hi-hat |
| 5 | Open hi-hat |
| 6 | Ride |

`Voice::outlet()` returns the corresponding dry outlet. Use outlet 0 for the
stock mix, or patch the dry voices through individual effects and sum them in
the graph. All seven outlets come from one render of each voice.
`Tr909::set_gain(voice, value)` adjusts the voice in its dry outlet and the
kit mix. Zero mutes, 64 is unity, and 127 adds nearly 6 dB.

```rust
use wavegraph_909::{Samples, Tr909, Voice};
use wavegraph_core::{Event, Process, ProcessContext};

let mut kit = Tr909::new(Samples {
    closed_hat: &[0x00, 0x40], ..Samples::X0XPROC1
}).expect("whole PCM frames");
let mut buses = [[0.0_f32; 4]; 7];
kit.process(&mut ProcessContext {
    frames: 4, inputs: &[], outputs: &mut buses.each_mut().map(|b| b.as_mut_slice()),
    events: &[Event { frame: 2, port: 0, message: Voice::ClosedHat }], emit: &mut Err,
});
assert_eq!(buses[Voice::ClosedHat.outlet()], [0.0, 0.0, 0.5, 0.0]);
assert_eq!(buses[0], buses[Voice::ClosedHat.outlet()]);
```

## MIDI wiring

[tr909.wg][wiring] connects one MIDI inlet to the six voice triggers. Edit its
outlet keys to change the kit's routing. The first key on each filtered outlet
is the transmit key. The build checks the voice names and rejects ambiguous
assignments. At run time `Tr909::note_on` accepts a decoded strike,
`Voice::from_midi_note` identifies its lane, and `Voice::midi_note` supplies
the preferred key for an outgoing strike. The parent rack chooses the channel.

Keys 36, 38, 39, 42, 46 and 51 select kick, snare, clap, closed hat, open hat
and ride on the factory maps of the [TR-8][tr8], [TR-8S][tr8s] and
[TR-1000][tr1000]. The WaveGraph patch also accepts 35, 40 and 44. Hardware
expansions, alternate sounds, layers and user note assignments can change
what those alternate keys play.

## Modeled drums

The [service notes][service] describe the original analog signal paths. The
kick sweeps a shaped triangle oscillator down to about 50 Hz, with a separate
short noise attack. The snare mixes two pitched shells with filtered noise.
The standalone models use stock decay settings. `Tr909::with_decay` sets
the kit's modeled amplitude decays as a percentage of stock.

The kick Tune control changes the oscillator's resting frequency while its
pitch sweep and amplitude envelope continue. Its range is 33.5 to 65.25 Hz.
MIDI uses quarter-Hz increments, with the stock 49.5 Hz at MIDI 64. CCs 16
through 19 control kick tune, kick decay, snare decay, and clap decay,
respectively. CC 75 sets all three decay percentages together.

Hosts can use `Tr909::apply_setting` to edit tuning in Hz or an individual
decay in whole percent, and `Tr909::controls` to read the sounding values.
With the `ui` feature, `ui::capture` binds a pointer gesture to one
instrument instance and parameter until release or cancellation.

The FM-1 and WG-338 use `BassDrum::parallel_drive` on the audible kick.
It mixes a clipped copy of the dry stem back into the pitch sweep, lifting
the tail and adding upper harmonics. The dry stem also keys the bass compressors.

`BassDrum`, `SnareDrum` and `HandClap` can each run independently as a
one-output `Process` with a unit trigger message. To embed the whole kit in
a mono instrument, call `Tr909::trigger` and `next_mix_frame`. The latter
renders directly into the mix without allocating stem buffers. Use
`next_voices` for one dry PCM frame per voice when mixing or keying an effect.

### Hand clap

`Voice::Clap` triggers a noise synthesizer. It also works on its own as
`HandClap`, a one-output process that accepts `()` to strike. The 909's
[circuit][clap] feeds shift-register noise through a band-pass filter into
two paths. A pulsed VCA produces the initial claps. A darker, more slowly
decaying path gives them a sense of room.

The model uses the component values around IC26b for a nominal 963 Hz filter.
Four bursts spaced about 10.7 ms apart approximate the transients in
[AudioRealism's individual-output captures][pack]. Retriggering restarts
the envelopes and carries the noise and filter state into the next hit.

## Play the kit

The host example auditions all six voices in a two-bar pattern with a four-on-the-floor kick,
snare and clap on two and four, offbeat open hats, closed hats and ride accents.
The host plays it at 126 BPM and lets the voices ring out. The three PCM hits
come from Fugue State Audio's synthesized `x0xproc1` kit. They occupy
148,124 bytes uncompressed.
The [sample credits](https://github.com/wavegraph-audio/wavegraph/blob/main/instruments/wavegraph-909/samples/README.md)
give the source WAVs, license and conversion command.

```sh
cargo run -q -p wavegraph-909 --example cymbals | ffplay -autoexit -nodisp -f s16le -sample_rate 44100 -i -
```

To audition your own recordings, pass three WAV paths in closed hat, open hat,
ride order. FFmpeg converts the files to mono at 44.1 kHz on the host.

```sh
cargo run -q -p wavegraph-909 --example cymbals -- ch.wav oh.wav ride.wav | ffplay -autoexit -nodisp -f s16le -sample_rate 44100 -i -
```

For comparison, [Janne G:son Berg's hardware captures][jgb] include 909 hats
and rides. Altemark published the recordings under CC BY 4.0. Freesound's
[FAQ][faq] flags the underlying Roland hi-hat and cymbal waveforms separately.
The example also accepts the extracted directory of [AudioRealism's TR-909
pack][pack]. Its `Readme.txt` requires permission to redistribute individual hits.

```sh
cargo run -q -p wavegraph-909 --example cymbals -- "$HOME/Downloads/TR-909-44.1kHz-16bit" | ffplay -autoexit -nodisp -f s16le -sample_rate 44100 -i -
```

## License

The Rust code is licensed under either of

- [Apache License, Version 2.0][apache]
- [MIT License][mit]

at your option.

The bundled cymbal samples are available under [CC0 1.0][cc0].

### Contribution

Unless you explicitly state otherwise, you license any contribution you
intentionally submit for inclusion in this work (as defined in the Apache-2.0
license) under both licenses above, without additional terms or conditions.

[service]: https://www.synfo.nl/servicemanuals/Roland/ROLAND_TR-909_SERVICE_NOTES.pdf#page=5
[wiring]: https://github.com/wavegraph-audio/wavegraph/blob/main/instruments/wavegraph-909/tr909.wg
[tr8]: https://cdn.roland.com/assets/media/pdf/TR-8_MIDI_Imple_Chart_e02_W.pdf
[tr8s]: https://static.roland.com/assets/media/pdf/TR-8S_MIDIImpleChart_eng01_W.pdf
[tr1000]: https://static.roland.com/assets/media/pdf/TR-1000_MIDI_ImpleChart_eng01_W.pdf
[rebirth]: https://www.deepsonic.ch/deep/docs_manuals/propellerhead_rebirth_rb338_v2.01_manual.pdf#page=35
[pack]: https://audiorealism.se/TR-909-SamplePack.html
[jgb]: https://freesound.org/people/altemark/packs/1643/
[faq]: https://freesound.org/help/faq/#what-sounds-are-legal-to-put-on-freesound
[clap]: https://www.firstpr.com.au/rwi/tr-909/TR-909-Sound-Mods.pdf#page=9

[crate-badge]: https://img.shields.io/crates/v/wavegraph-909?logo=rust
[crate]: https://crates.io/crates/wavegraph-909
[docs-badge]: https://docs.rs/wavegraph-909/badge.svg
[docs]: https://docs.rs/wavegraph-909/
[ci-badge]: https://github.com/wavegraph-audio/wavegraph/actions/workflows/wavegraph-909.yml/badge.svg?branch=main&event=push
[ci]: https://github.com/wavegraph-audio/wavegraph/actions/workflows/wavegraph-909.yml
[chat-image]: https://img.shields.io/badge/discord-join_chat-blue.svg
[chat-link]: https://discord.gg/bq8NYQWzm5
[apache]: https://github.com/wavegraph-audio/wavegraph/blob/main/instruments/wavegraph-909/LICENSE-APACHE
[mit]: https://github.com/wavegraph-audio/wavegraph/blob/main/instruments/wavegraph-909/LICENSE-MIT
[cc0]: https://github.com/wavegraph-audio/wavegraph/blob/main/instruments/wavegraph-909/samples/LICENSE-CC0
