# wavegraph-fm1-core

[![crates.io][crate-badge]][crate]
[![docs.rs][docs-badge]][docs]
[![Build status][ci-badge]][ci]
[![Project Chat][chat-image]][chat-link]

Run a WaveGraph patch on CPU1 of the M-VAVE FM-1. CPU0 owns RTICX, the DAC,
and application tasks. Each render covers 128 stereo frames at about 44.1 kHz.
The runtime transfers one application-owned block between cores without allocation.

The [tone example](https://github.com/fm1-rust/wavegraph/blob/main/wavegraph-fm1-core/examples/tone.rs) is a complete firmware. It binds a
monosynth to a one-node bytecode program and plays A4. The
[WaveGraph app](https://github.com/fm1-rust/wavegraph/blob/main/wavegraph-fm1/src/firmware.rs) adds panel controls, async
graph edits, MIDI, scope capture and worker timing to the same driver.

## Build the tone

Install `fm1-cli` and set `RUSTC`, `PI32V2_BIN` and `PI32V2_TARGET` as
described in [the demo build instructions](https://github.com/fm1-rust/wavegraph/blob/main/wavegraph-fm1/README.md#build-and-flash).
From the workspace root run

```sh
./wavegraph-fm1-core/build-tone.sh
```

## Start a separate application

Use the published crates for your dependencies. Keep a WaveGraph checkout
beside your project for the tone example and build script below. Copy
`wavegraph-fm1-core/examples/tone.rs` from that checkout to your project's
`src/main.rs`. For a standalone package, use edition 2024 and add these
entries to `Cargo.toml`.

```toml
[dependencies]
fm1-audio = "0.2.1"
fm1-rticx = "0.2.1"
static_cell = "2.1.1"
wavegraph-dsp = "0.1"
wavegraph-fm1-core = "0.1"
wavegraph-monosynth = "0.1"
wavegraph-sample = "0.1"

[profile.firmware]
inherits = "release"
opt-level = 3
codegen-units = 1
lto = true
panic = "abort"
```

The graph uses `wavegraph_sample::I24` and writes signed Q23 `i32` samples
to the DAC. Generate a lockfile with `cargo generate-lockfile`, then run
`WAVEGRAPH_LINK_SCRIPT=wavegraph-app-only.ld ../wavegraph/wavegraph-fm1-core/build.sh`
in the new project. The helper
links the crate's startup archive and linker script with the FM-1 large-program
code model. The ELF appears under `target/pi32v2-none/firmware/` with your
binary's name. Package that ELF with `fm1 package --app-only <ELF>`. The full demo's
build script shows how to package a separate upper-flash asset section.

## Wire in a graph

1. Implement `Render` on the owner of the patch and declare it once with
   `dsp_worker!(static DSP: MyRenderer)`. Its block can be a mono Q23 array,
   a stereo `OutputBlock`, or a struct implementing `AudioBlock::write`.
   Put control snapshots and returned telemetry in that struct. Keep large
   buses and node tables in static storage and move their exclusive references.
2. Call `unsafe { peer::start() }` once at the beginning of RTICX init, before
   `Board::take()` and with interrupts disabled. Status 1 means CPU1 passed
   the BSP handshake. Take the board, split an `EditQueue<P>`, then pass the
   renderer, a static mutable block, and the edit host to `DSP.connect(...)`.
   The edit controller and host both stay on CPU0. CPU1 reads the snapshots
   in the block and owns the graph across calls.
3. Use `driver.request` to prepare the first block and obtain its revision from
   `host.begin_block`. Prime it with `wait_first_blocking()` in init, or
   `wait_first().await` in a task after starting the RTICX deadline clock.
   Call `start_output` while ALNK0 is masked and give the output and driver
   to its handler before unmasking it.
4. In ALNK0, call `driver.refill(&mut output, master)`. On `Ok(Some(half))`,
   use any returned telemetry, then call `driver.request` for the next block.
   `Ok(None)` means no DMA half was due. Rendering can skip frames after a
   missed deadline. Use the supplied `first_frame` to advance sequencers.
   Only current PCM written to the DAC acknowledges a graph edit.
   Use `refill_with_tap` to read the pre-MASTER job and post-MASTER stereo
   samples after a confirmed write. A silent fallback passes `None` for the
   job. A late or unserviced half skips the tap.
5. A terminal worker fault holds CPU1. Drop the driver to close pending edits.
   The demo keeps serving silence and displays the fault. The tone example
   uses `peer::download()` in its panic handler to return to the bootloader.

The linker reserves a 12 KiB CPU1 user stack and checks a 1 KiB margin under
the CPU0 stacks. Use the demo's stack watermark and deadline measurements
when sizing a larger renderer.

The runtime links the BSP storage script and lets CPU0 open and load the store even
before `DSP.connect`. Between jobs CPU1 can park in SRAM for each flash
transfer. A render already in progress finishes and publishes its block first.
Perform explicit saves on CPU0 when audio can be paused. A worker that misses
the BSP's 5 ms checkpoint deadline yields `Error::Busy`. Retry with the
same bank snapshot. If the commit landed before its readback timed out, the
retry recognizes the saved bytes and skips the write. A sector erase can
outlast the DAC refill interval. The application owns the other DMA and
interrupt exclusions documented by `StoragePort::open`.

WaveGraph's application linker script sets the bank geometry before including
the BSP script. Every FM-1 build uses the same reservation and audio pause for
SEQ saves.

## License

The Rust code is licensed under either of

- [Apache License, Version 2.0][apache]
- [MIT License][mit]

at your option.

### Contribution

Unless you explicitly state otherwise, you license any contribution you
intentionally submit for inclusion in this work (as defined in the Apache-2.0
license) under both licenses above, without additional terms or conditions.

[crate-badge]: https://img.shields.io/crates/v/wavegraph-fm1-core?logo=rust
[crate]: https://crates.io/crates/wavegraph-fm1-core
[docs-badge]: https://docs.rs/wavegraph-fm1-core/badge.svg
[docs]: https://docs.rs/wavegraph-fm1-core/
[ci-badge]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-fm1-core.yml/badge.svg?branch=main&event=push
[ci]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph-fm1-core.yml
[chat-image]: https://img.shields.io/badge/discord-join_chat-blue.svg
[chat-link]: https://discord.gg/bq8NYQWzm5
[apache]: https://github.com/fm1-rust/wavegraph/blob/main/wavegraph-fm1-core/LICENSE-APACHE
[mit]: https://github.com/fm1-rust/wavegraph/blob/main/wavegraph-fm1-core/LICENSE-MIT
