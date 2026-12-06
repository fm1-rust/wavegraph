Play a patch and control the rack from a second terminal.

# Playback

Install the player with `cargo install --locked wavegraph`. Run `wavegraph` to
play the bundled [3389 rack](crate::RACK_3389) at 122 BPM, or pass the path
to a UTF-8 `.wg` file. Ctrl-C exits. Restart the player to load edits to a file.

| Command | What it does |
| --- | --- |
| `wavegraph my-patch.wg --tempo 128` | Play the file at the given tempo (30–300 BPM). |
| `wavegraph --list-outputs` | List audio outputs and identify the system default. Playback follows the default device. |
| `wavegraph --check my-patch.wg` | Compile the file, bind its processors, print the node count and stereo buses, then exit. |
| `wavegraph --headless my-patch.wg` | Run the DSP at playback speed and discard the audio. |

From the workspace root, `cargo run --release --locked -p wavegraph -- my-patch.wg`
plays a file using the checkout. Device playback supports macOS 14.2+, 64-bit
Linux and Windows. Building requires Rust 1.95+ and, on Debian or Ubuntu,
`libasound2-dev` and `pkg-config`.

# Control the rack with `wr`

On Unix the player listens on a per-user socket. Install the client with
`cargo install --locked wavegraph-remote` and run `wr` in another terminal.
With the factory rack playing, enter these commands at the prompt.

```text
graph
select acid
cc 74 95
select strip1
cc 84 127
stop
play
```

`graph` lists the running nodes. CC 74 moves the first bass line's cutoff,
and CC 84 switches on its strip's slicer. `play` restarts the sequences at
step one. Closing `wr` leaves the rack playing.

To run a second player, pass the same `--socket PATH` to it and its client.
Use `wavegraph --no-socket` for playback without a listener. See the
[effect controls](crate::guide::effects) and the [`wr` command reference][wr].

# Logs

The player logs playback settings, output changes, the socket path and incoming
commands to stderr at `INFO`. Each client has a connection ID. Graph queries
record the request ID and whether the first block has reached the output.
Use `-q` to suppress remote traffic while keeping playback status and warnings.
`RUST_LOG` accepts module filters, for example `RUST_LOG=warn,wavegraph::audio=info`.
`-q` still applies when verbose logging is enabled. The background log writer
can drop lines if stderr falls behind.

[wr]: https://docs.rs/wavegraph-remote/latest/wavegraph_remote/#cli
