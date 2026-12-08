# wavegraph-808

[![crates.io][crate-badge]][crate]
[![docs.rs][docs-badge]][docs]
[![Build status][ci-badge]][ci]
[![Project Chat][chat-image]][chat-link]

An allocation-free, synthesized four-part rhythm section for WaveGraph.
Each kick strike adds a pulse to a ringing 51 Hz body with a short pitch
transient. Turning up Decay lets that low note ring across strikes. The snare
blends 180 Hz and 330 Hz shells with high-pass-filtered noise. The kick body
and both shells use the monosynth's `percussion::DampedResonator`. Both hats
gate the same six free-running square waves. These are original, lightweight
voice models.

| Voice | MIDI note | Kit outlet |
| --- | ---: | ---: |
| Kick | 36 | 1 |
| Snare | 38 | 2 |
| Closed hi-hat | 42 | 3 |
| Open hi-hat | 46 | 4 |

`Voice::from_midi_note` accepts each key in a voice's `keys=` list.
`Voice::midi_note` returns its first key for outgoing strikes. Both
methods are generated at build time from [tr808.wg][wiring].

Outlet 0 carries the mono mix. The four stems and the mix come from the same
render. To insert an effect on a child, route its stem through the effect and
sum the desired stems. A meter or sidechain can tap a stem alongside the mix.

Construct `Tr808::new(numerator, denominator)` with the graph clock (for the
FM-1, 24_000_000 / 544 Hz). Send `Message::Strike` to inlet 0, or translate
MIDI note-ons with `Message::note_on`. Velocity zero and note-offs leave
one-shot tails ringing. `Message::Accent` sets the shared excitation boost for
subsequent hits. Set it before strikes on an accented step. A closed hat
chokes a ringing open hat. Both struck on the same frame give a short open
hat in either event order.

`BassDrum`, `SnareDrum` and `HiHat` also implement `Process<u8, S>`,
where the message is strike velocity. Connect a `Metal` signal to inlet 1
of each standalone hat. Share one source to reproduce the kit wiring.
Kick Tone and Decay, snare Tone and Snappy, and individual voice levels
accept values from 0 to 127.

## License

The Rust code is licensed under either of

- [Apache License, Version 2.0][apache]
- [MIT License][mit]

at your option.

### Contribution

Unless you explicitly state otherwise, you license any contribution you
intentionally submit for inclusion in this work (as defined in the Apache-2.0
license) under both licenses above, without additional terms or conditions.

[wiring]: https://github.com/wavegraph-audio/wavegraph/blob/main/instruments/wavegraph-808/tr808.wg
[crate-badge]: https://img.shields.io/crates/v/wavegraph-808?logo=rust
[crate]: https://crates.io/crates/wavegraph-808
[docs-badge]: https://docs.rs/wavegraph-808/badge.svg
[docs]: https://docs.rs/wavegraph-808/
[ci-badge]: https://github.com/wavegraph-audio/wavegraph/actions/workflows/wavegraph-808.yml/badge.svg?branch=main&event=push
[ci]: https://github.com/wavegraph-audio/wavegraph/actions/workflows/wavegraph-808.yml
[chat-image]: https://img.shields.io/badge/discord-join_chat-blue.svg
[chat-link]: https://discord.gg/bq8NYQWzm5
[apache]: https://github.com/wavegraph-audio/wavegraph/blob/main/instruments/wavegraph-808/LICENSE-APACHE
[mit]: https://github.com/wavegraph-audio/wavegraph/blob/main/instruments/wavegraph-808/LICENSE-MIT
