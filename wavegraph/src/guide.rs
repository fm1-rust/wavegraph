//! Guides to the command-line player, desktop patch language and Unix C API.

#[doc = include_str!("guide/player.md")]
pub mod player {}

#[doc = include_str!("guide/patches.md")]
pub mod patches {}

#[doc = include_str!("../effects.md")]
pub mod effects {}

#[doc = concat!(
    include_str!("guide/c_api.md"),
    "\n[header]: https://docs.rs/crate/wavegraph/", env!("CARGO_PKG_VERSION"), "/source/include/wavegraph.h",
    "\n[example]: https://docs.rs/crate/wavegraph/", env!("CARGO_PKG_VERSION"), "/source/examples/embed.c",
)]
pub mod c_api {}
