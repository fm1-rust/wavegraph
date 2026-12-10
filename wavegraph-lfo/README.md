# wavegraph-lfo

[![crates.io][crate-badge]][crate]
[![docs.rs][docs-badge]][docs]
[![Build status][ci-badge]][ci]
[![Project Chat][chat-image]][chat-link]

An allocation-free, frame-clocked WaveGraph control source. Its Pd-style
message outlet emits a bipolar float at frame zero of each nonempty processing
block. The host sets the frequency in Hz, chooses the shape and maps the float
to a destination and depth. Phase is continuous across rate and shape edits.
Choose a block rate well above the highest modulation frequency.

For controls edited in discrete steps, `ParameterOffset` rounds the bipolar
output to a signed offset on one instrument parameter. FM-1 applies it to a
copy of the current panel settings and includes the assignment generation in
the target, so replacing a voice also retires its modulation route.

The control-rate LFO and the audio-rate Flanger share the Q0.32 `Phase`
accumulator. A `PhaseControl` supplies the increment per audio frame and
an optional transport position. Audio processors can read its integer
triangle directly between control messages.

## License

The Rust code is licensed under either of

- [Apache License, Version 2.0][apache]
- [MIT License][mit]

at your option.

### Contribution

Unless you explicitly state otherwise, you license any contribution you
intentionally submit for inclusion in this work (as defined in the Apache-2.0
license) under both licenses above, without additional terms or conditions.

[crate-badge]: https://img.shields.io/crates/v/wavegraph-lfo?logo=rust
[crate]: https://crates.io/crates/wavegraph-lfo
[docs-badge]: https://docs.rs/wavegraph-lfo/badge.svg
[docs]: https://docs.rs/wavegraph-lfo/
[ci-badge]: https://github.com/wavegraph-audio/wavegraph/actions/workflows/wavegraph-lfo.yml/badge.svg?branch=main&event=push
[ci]: https://github.com/wavegraph-audio/wavegraph/actions/workflows/wavegraph-lfo.yml
[chat-image]: https://img.shields.io/badge/discord-join_chat-blue.svg
[chat-link]: https://discord.gg/bq8NYQWzm5
[apache]: https://github.com/wavegraph-audio/wavegraph/blob/main/wavegraph-lfo/LICENSE-APACHE
[mit]: https://github.com/wavegraph-audio/wavegraph/blob/main/wavegraph-lfo/LICENSE-MIT
