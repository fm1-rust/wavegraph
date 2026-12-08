# wavegraph-adsr

[![crates.io][crate-badge]][crate]
[![docs.rs][docs-badge]][docs]
[![Build status][ci-badge]][ci]
[![Project Chat][chat-image]][chat-link]

A sample-clocked, allocation-free ADSR for amplitude control. Attack is linear.
Decay and release use quadratic curves that reach their targets on the final
frame. Prepare one timing per instrument and keep one envelope per voice.

```rust
use wavegraph_adsr::{Adsr, Envelope};

let patch = Adsr { attack_us: 2_000, decay_us: 0, sustain_percent: 100, release_us: 2_000 };
let timing = patch.at_sample_period(1.0 / 1000.0);
let mut voice = Envelope::IDLE;
voice.gate_on(&timing);
assert_eq!(voice.advance(&timing), 0.5);
assert_eq!(voice.advance(&timing), 1.0);
voice.gate_off(&timing);
assert_eq!(voice.advance(&timing), 0.25);
assert_eq!(voice.advance(&timing), 0.0);
assert!(voice.is_idle());
```

For a live edit, prepare the new timing and call `voice.retime(&old, &new)`
for each voice before its next sample. Each voice continues from its current
gain. Reopening the gate during release attacks from the tail. Assign
`Envelope::IDLE` before gating on to start a fresh strike from silence.

## License

The Rust code is licensed under either of

- [Apache License, Version 2.0][apache]
- [MIT License][mit]

at your option.

### Contribution

Unless you explicitly state otherwise, you license any contribution you
intentionally submit for inclusion in this work (as defined in the Apache-2.0
license) under both licenses above, without additional terms or conditions.

[crate-badge]: https://img.shields.io/crates/v/wavegraph-adsr?logo=rust
[crate]: https://crates.io/crates/wavegraph-adsr
[docs-badge]: https://docs.rs/wavegraph-adsr/badge.svg
[docs]: https://docs.rs/wavegraph-adsr/
[ci-badge]: https://github.com/wavegraph-audio/wavegraph/actions/workflows/wavegraph-adsr.yml/badge.svg?branch=main&event=push
[ci]: https://github.com/wavegraph-audio/wavegraph/actions/workflows/wavegraph-adsr.yml
[chat-image]: https://img.shields.io/badge/discord-join_chat-blue.svg
[chat-link]: https://discord.gg/bq8NYQWzm5
[apache]: https://github.com/wavegraph-audio/wavegraph/blob/main/wavegraph-adsr/LICENSE-APACHE
[mit]: https://github.com/wavegraph-audio/wavegraph/blob/main/wavegraph-adsr/LICENSE-MIT
