# wavegraph

[![crates.io][crate-badge]][crate]
[![Build status][ci-badge]][ci]
[![Project Chat][chat-image]][chat-link]

Embed the WaveGraph audio engine in a Rust application or run it as a
standalone player on macOS, 64-bit Linux or Windows. The included
[3389 patch][3389] has two TB-303s, a TR-808 and a TR-909. Its four
channels each have two insert slots and beat effects. The isolated 909 kick feeds the sidechain inputs.
The mixer routes the dry mix, reverb and delay to a stereo master.

The DSP library published as `wavegraph` 0.1.0 now lives in [`wavegraph-core`][core-crate].
If your code imports `wavegraph::Process`, keep those imports by changing
the dependency in `Cargo.toml` to `wavegraph = { package = "wavegraph-core", version = "0.1" }`.

## Play a patch

Building the host requires Rust 1.95 or later. On Debian or Ubuntu, install
`libasound2-dev` and `pkg-config` before building.
On macOS 14.2 or later and on Windows, the Rust toolchain and platform SDK
provide the build dependencies. Install the host from crates.io and start the
bundled 3389 rack.

```sh
cargo install --locked wavegraph
wavegraph
```

You can also run a patch directly from a workspace checkout.

```sh
cargo run --release --locked -p wavegraph -- wavegraph/patches/3389.wg
```

Omit the filename to play the bundled copy of 3389. Use `--tempo 128`
to change the tempo from the default 122 BPM, or `--list-outputs` to
list output devices and see the current default. Ctrl-C exits.

## Control the patch with wr

On Unix, the host listens on a per-user socket by default. In a second
terminal, install and run the client.

```sh
cargo install --locked wavegraph-remote
wr
```

To run another host, give both it and its client the same `--socket PATH`.
Use `wavegraph --no-socket` for standalone playback.

At the `wr` prompt, try

```text
graph
select acid
cc 74 95
select strip1
cc 84 127
stop
play
```

CC 74 changes the first 303's cutoff. CC 84 enables the first strip's slicer.
`play` restarts the sequences on step one. The patch keeps playing when a
client disconnects. See the [effect controls][effects] and the
[`wr` guide][remote] for the other commands.

## Playback logs

By default the host logs playback settings, the socket path and output device
at `INFO` on stderr. It also logs commands received from `wr` at `INFO`.
Each connection has its own ID. MIDI events show the decoded command and its
arguments. Graph queries include the request ID and whether the first audio
block has been accepted.

Use `-q` or `--quiet` to suppress remote traffic while retaining playback
status and warnings.

```sh
wavegraph -q
```

`RUST_LOG` controls the overall level and accepts module filters, such as
`RUST_LOG=warn,wavegraph::audio=info`. The quiet flag also applies when
`RUST_LOG` enables verbose output. A background thread writes the logs and
can drop lines if stderr falls behind.

## Embed the host

Depend on `wavegraph` with `default-features = false` to use the library
without the command-line parser or logging subscriber. A desktop UI can
start a host from its main thread and send MIDI directly. The host owns a
Tokio I/O thread and a dedicated DSP thread.

```rust,no_run
use wavegraph::{Host, MidiCommand, OutputMode, RACK_3389};

fn main() -> std::io::Result<()> {
    let host = Host::start(RACK_3389, 122, OutputMode::Device)?;
    host.control().send(MidiCommand::Stop)?;
    // Keep `host` for the lifetime of the application.
    host.shutdown()
}
```

The control handle can be cloned. Its `send` method returns
`WouldBlock` when the DSP command queue is full, so a UI thread can
choose when to retry.

### Use an existing Tokio runtime

If the application already drives Tokio, create a `Session` on that
runtime. The application chooses which connections to accept and when to
stop playback. For example, this function takes an already-bound TCP
listener and an application shutdown future.

```rust
use std::io;
use tokio::net::TcpListener;
use wavegraph::{OutputMode, RACK_3389, Session, compile};

async fn play_on_tcp(
    listener: TcpListener,
    shutdown: impl Future<Output = io::Result<()>>,
) -> io::Result<()> {
    let session = Session::new(compile(RACK_3389)?, 122, OutputMode::Device)?;
    let rpc = session.control().rpc()?;
    session.run_until(async {
        tokio::select! {
            result = rpc.serve_tcp(listener) => result,
            result = shutdown => result,
        }
    }).await
}
```

The library opens a listener only when the application requests one.
Choose a loopback address for local TCP control. TCP carries the same
unauthenticated, length-prefixed MIDI and graph messages as the Unix
socket. If the application already has a connected stream, pass it to
`rpc.serve(stream)`. It accepts any Tokio `AsyncRead + AsyncWrite + Unpin`
stream, including an in-process `tokio::io::duplex` endpoint.

### Pass a connected Unix socket

A caller can supply one end of an `AF_UNIX` stream socketpair directly.
This needs neither a socket path nor an accept loop.

```rust,no_run
#[cfg(unix)]
fn attach(
    host: &wavegraph::Host,
    socket: std::os::fd::OwnedFd,
) -> std::io::Result<tokio::task::JoinHandle<std::io::Result<()>>> {
    let rpc = host.control().rpc()?;
    Ok(host.runtime().spawn(async move { rpc.serve_unix_fd(socket).await }))
}
```

The future takes ownership of the connected descriptor, sets it to
nonblocking mode and closes it when the connection ends.

### Start and stop the host from C

On Unix, the optional `ffi` feature exposes the host through
[`wavegraph.h`][c-header]. Build the shared library and run
the [C socketpair example][c-example] from the workspace root.

```sh
cargo rustc --release --locked -p wavegraph --lib --no-default-features --features ffi --crate-type cdylib
cc -std=c11 -Iwavegraph/include wavegraph/examples/embed.c -Ltarget/release \
  -lwavegraph -Wl,-rpath,"$PWD/target/release" -o target/embed-c
target/embed-c
```

Create a stream socketpair and pass one endpoint to the host. For a
`.wg` file already read into memory, startup is a single call.

```c
WavegraphHost *host = NULL;
WavegraphStatus status = wavegraph_host_start_source(
    sockets[0], source_bytes, source_length, 122, false, &host);
close(sockets[0]);
```

The call duplicates the descriptor and borrows the UTF-8 source for the
duration of compilation. On success, the DSP is ready, Tokio services
the peer socket, and audio follows the default playback device. Pass
`true` for headless output. Use the peer for length-prefixed MIDI and
graph discovery. Closing the peer ends the connection and playback continues.

To start several engines from one patch, call `wavegraph_compile` once
and pass its result to `wavegraph_host_start` for each socketpair.
Each host owns its bound graph. Release the compiled handle with
`wavegraph_patch_free` after the last startup call. A NULL patch selects
the bundled 3389 rack. Failed calls provide a UTF-8 diagnostic through
`wavegraph_last_error()` on the calling thread.

`wavegraph_host_shutdown(&host, timeout_ms)` signals the same session
shutdown as the [remote shutdown request][remote-protocol].
The local call works after a disconnect or while the remote stream is
backed up. The runtime closes the audio queue, wakes and joins the DSP
worker, and drops its I/O tasks. If the wait expires, the function
returns `WAVEGRAPH_TIMEOUT` and keeps the handle for another call. Zero
polls. Once the host finishes its work, the call joins its OS thread
(including thread-local cleanup) and clears the handle. Call it even
when the peer initiated shutdown.

The C header is checked in. To regenerate it, use cbindgen 0.29.4.

```sh
cbindgen --config wavegraph/cbindgen.toml wavegraph/src/ffi.rs --output wavegraph/include/wavegraph.h
```

## Write a patch

This patch plays four sixteenth-note steps on a 303 and sends its output to
both speakers at half gain.

```text
node acid tb303 ch=1 wave=square steps=38!,-,45,-
gain trim acid.out 64
output left trim.out
output right trim.out
```

Each comma advances one sixteenth. A dash is a rest. An exclamation mark
accents a bass note or 808 hit. A drum step can combine hits, for example
`36+42`. A node with `ch=1` through `ch=16` accepts MIDI on that channel.
The [compiler grammar][grammar] describes signal connections,
gains, mixes and stereo output selection.

The FM-1 builds its [factory graph][factory-graph]
with the same compiler. Each host supplies its own native objects. The FM-1
binds four assignable channel players and one insert rack. The desktop patch
names each instrument and strip separately. For remote discovery, use
alphanumeric node aliases of up to 32 characters.

Pass `--check FILE.wg` to compile and bind the patch without opening an audio
device. `--headless` runs the DSP at playback speed with a clocked null output.
Restart the host to pick up edits to a file.

## DSP and device playback

The DSP thread owns the bound program, instruments, effects and signal buses.
It renders 128 stereo Q23 frames at 44.1 kHz, the source rate of the 909
cymbals. The sequencer places note events at sample offsets within each block.
Live MIDI commands enter at the next render boundary.

Tokio services the audio port and any attached remote connections. A bounded
channel holds two rendered blocks. When the output queue
fills, the host retains the pending block and the DSP thread waits once the
channel fills. The same backpressure pauses the sample clock if the output
goes offline.

[`wavegraph-audio`][audio] follows the default output and converts
the graph's PCM to the device format and sample rate. CPAL drives the device
callback through CoreAudio on macOS, ALSA on Linux and WASAPI on Windows.
The host publishes the graph to `wr` after the output accepts its first
block. Each native object reports its actual ports, and the graph includes
the compiled program and both output bus bindings.

## License

The Rust code is licensed under either of

- [Apache License, Version 2.0][apache]
- [MIT License][mit]

at your option.

### Contribution

Unless you explicitly state otherwise, you license any contribution you
intentionally submit for inclusion in this work (as defined in the Apache-2.0
license) under both licenses above, without additional terms or conditions.

[3389]: https://github.com/fm1-rust/wavegraph/blob/main/wavegraph/patches/3389.wg
[c-header]: https://github.com/fm1-rust/wavegraph/blob/main/wavegraph/include/wavegraph.h
[c-example]: https://github.com/fm1-rust/wavegraph/blob/main/wavegraph/examples/embed.c
[remote-protocol]: https://github.com/fm1-rust/wavegraph/blob/main/wavegraph-remote/README.md#protocol-and-scope
[effects]: https://github.com/fm1-rust/wavegraph/blob/main/wavegraph/effects.md
[remote]: https://crates.io/crates/wavegraph-remote
[grammar]: https://github.com/fm1-rust/wavegraph/blob/main/wavegraph-compiler/GRAMMAR.md
[factory-graph]: https://github.com/fm1-rust/wavegraph/blob/main/wavegraph-fm1/assets/rack/graph.wg
[audio]: https://docs.rs/wavegraph-audio/
[crate-badge]: https://img.shields.io/crates/v/wavegraph?logo=rust
[crate]: https://crates.io/crates/wavegraph
[core-crate]: https://crates.io/crates/wavegraph-core
[ci-badge]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph.yml/badge.svg?branch=main&event=push
[ci]: https://github.com/fm1-rust/wavegraph/actions/workflows/wavegraph.yml
[chat-image]: https://img.shields.io/badge/discord-join_chat-blue.svg
[chat-link]: https://discord.gg/bq8NYQWzm5
[apache]: https://github.com/fm1-rust/wavegraph/blob/main/wavegraph/LICENSE-APACHE
[mit]: https://github.com/fm1-rust/wavegraph/blob/main/wavegraph/LICENSE-MIT
