# wavegraph-sample

[![crates.io][crate-badge]][crate]
[![docs.rs][docs-badge]][docs]
[![Build status][ci-badge]][ci]
[![Project Chat][chat-image]][chat-link]

PCM sample types such as `I24`, format conversions, and the `Sample` trait
from RustAudio's `dasp_sample`. The default build uses `core` and requires
no allocator. Enable the `std` feature to use the standard library's
floating-point square roots.

With `std` disabled, upstream's `FloatSample::sample_sqrt` uses a
Newton approximation. It returns NaN for positive infinity and can lose
precision on subnormal inputs.

## Upstream

This crate is a fork of the [`dasp_sample` source and tests][source] at
`d0892971a3b72dee9b3ff0d16f94b0962605e858`. WaveGraph is waiting for an upstream
`dasp_sample` release containing the [stable `no_std` fix][stable]. The published
0.11.0 release uses `core_intrinsics` with `std` disabled. [Upstream issue
#187][release] requests a new release that includes the license files.

The fork uses the name `wavegraph_sample` in Rust and makes `std`
opt-in. It removes the unused `extern crate alloc` that makes a freestanding
binary require a global allocator. To replace this fork, an upstream release
must also work without a global allocator.

## License

Copyright (c) 2016 RustAudio Developers and (c) 2026 WaveGraph Developers.

The Rust code is licensed under either of

- [Apache License, Version 2.0][apache]
- [MIT License][mit]

at your option.

### Contribution

Unless you explicitly state otherwise, you license any contribution you
intentionally submit for inclusion in this work (as defined in the Apache-2.0
license) under both licenses above, without additional terms or conditions.

[crate-badge]: https://img.shields.io/crates/v/wavegraph-sample?logo=rust
[crate]: https://crates.io/crates/wavegraph-sample
[docs-badge]: https://docs.rs/wavegraph-sample/badge.svg
[docs]: https://docs.rs/wavegraph-sample/
[ci-badge]: https://github.com/wavegraph-audio/wavegraph/actions/workflows/wavegraph-sample.yml/badge.svg?branch=main&event=push
[ci]: https://github.com/wavegraph-audio/wavegraph/actions/workflows/wavegraph-sample.yml
[chat-image]: https://img.shields.io/badge/discord-join_chat-blue.svg
[chat-link]: https://discord.gg/bq8NYQWzm5
[source]: https://github.com/RustAudio/dasp/tree/d0892971a3b72dee9b3ff0d16f94b0962605e858/dasp_sample
[stable]: https://github.com/RustAudio/dasp/pull/184
[release]: https://github.com/RustAudio/dasp/issues/187
[mit]: https://github.com/wavegraph-audio/wavegraph/blob/main/wavegraph-sample/LICENSE-MIT
[apache]: https://github.com/wavegraph-audio/wavegraph/blob/main/wavegraph-sample/LICENSE-APACHE
