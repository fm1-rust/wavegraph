# WG-338

Play two 303 bass lines, an 808 and a 909 through WaveGraph's factory
mixer and effects. Version 0.0.1 is a command-line preview of the desktop
rack. It starts silent. To hear the factory sequence, run

```sh
cargo install --locked wg338 --version 0.0.1
wg338 --play
```

Press Enter to stop. To edit the routing and sequences in a text editor,
save the patch with `wg338 --patch > 3389.wg`. On Debian and Ubuntu,
building the player requires `pkg-config` and `libasound2-dev`.

The [desktop rack](https://github.com/fm1-rust/wavegraph/tree/main/wg338)
adds the instrument panels, pattern editor and FM-1 synchronization.
