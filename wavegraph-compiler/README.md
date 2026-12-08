# wavegraph-compiler

[![crates.io][crate-badge]][crate]
[![docs.rs][docs-badge]][docs]
[![Build status][ci-badge]][ci]
[![Project Chat][chat-image]][chat-link]

Compile a WaveGraph Language (WGL) patch (`.wg`) to signal bytecode. The
caller supplies a catalog of native object types and their named signal ports.
The compiler returns the bytecode, the native object declarations in binding
order, and the left and right output bus IDs. It supports `no_std` with `alloc`.

This patch averages a stereo input on the left output and sends the original
right channel to the right output. The [render test][render] compiles
the [patch file][stereo] and checks both channels through the
`wavegraph-dsp` interpreter.

```text
node input stereo
gain halfLeft input.left 64
gain halfRight input.right 64
mix mono halfLeft.out halfRight.out
output left mono.out
output right input.right
```

## Language

Write one statement per line. Whitespace separates tokens. A `#` anywhere
starts a comment that runs to the end of the line. Blank lines are ignored.
Object aliases start with an ASCII letter and can contain ASCII letters,
digits and underscores. Aliases and port names are case-sensitive. In a port
reference, the first dot separates the alias from the catalog's port name.

| Statement | Meaning |
| --- | --- |
| `node NAME TYPE [KEY=VALUE ...]` | Declare a native object. The caller interprets its constructor options. |
| `connect SOURCE.OUTLET DESTINATION.INLET` | Connect a named signal outlet to a named signal inlet. Each inlet takes one source. An outlet can feed several inlets. |
| `gain NAME SOURCE.OUTLET LEVEL` | Scale a signal by LEVEL/128 (0–255). The result is `NAME.out`. |
| `mix NAME A.OUTLET B.OUTLET` | Sum two signals with saturation. The result is `NAME.out`. |
| `output left SOURCE.OUTLET`, `output right SOURCE.OUTLET` | Bind the two physical outputs. Both can use the same bus. |
| `patch TYPE` … `end` | Define a reusable patch at file scope. Instantiate it with `node NAME TYPE`. |
| `inlet NAME` | Receive a cable from the parent. Use `NAME.out` inside the patch. |
| `outlet NAME SOURCE.OUTLET` | Expose a source as a named outlet of this instance. |
| `outlet NAME SOURCE.OUTLET keys=36,35` | Forward these keys on a MIDI note outlet. The first key is preferred for transmission. |

Connections may precede declarations. Native object IDs follow declaration
order. The compiler schedules producers before consumers, breaking ties by
declaration order. An invalid connection, an undriven inlet, or a signal cycle
produces a diagnostic with a source line. The bytecode can address 256 native
objects and 256 signal buses.

On a `node` line, each option occupies one token. Its first `=` separates a
nonempty key and value. Each key may appear once per node. The compiler passes
options to the host in source order. For example, the desktop sequencer reads
`steps=36!+39,42,-` as an accented 36 together with 39, then 42, then a rest.
Both `left` and `right` must be bound once in the top-level signal patch.

### Subpatches

```text
patch Half
    inlet audio
    gain trim audio.out 64
    outlet out trim.out
end

node input stereo
node monitor Half
connect input.left monitor.audio
output left monitor.out
output right input.right
```

Definitions may follow their instances and refer to other definitions in the
same file. Local patch types take precedence over native types. Each instance
gets its own native leaves, identified by paths such as `kit.snare`. The
compiler expands them in declaration order. Wiring through a boundary adds
no native call, bus or audio block of latency. Constructor options belong to
native leaves. Recursive instantiation, feedback through transparent ports,
and expansion beyond 4,096 subpatch instances produce compile errors.

### MIDI note routing

`compile_note_patch` compiles a single MIDI inlet and named message outlets.
An outlet without a filter forwards everything it receives. Chaining filters
intersects their key sets. Separate outlets can select the same key to layer
voices, in outlet declaration order. Routing selects destinations for the
original note. The host retains its frame, velocity and channel binding.

The [909 patch][tr909-wg] uses a shared inlet and a two-outlet hat subpatch.
Its build script binds the result to the kit's Rust voices. The firmware
executes static dispatch on the strike frame.

See the [grammar design notes][grammar] for the rationale behind the syntax
and the PEG parser.

## Compile a patch in Rust

Add the compiler to your application with `cargo add wavegraph-compiler@0.1`.
The catalog below defines one object type with a single signal outlet.

```rust
use wavegraph_compiler::{NodeSpec, compile};

let source = "node source input\ngain half source.out 64\noutput left source.out\noutput right half.out";
let patch = compile(source, |kind| {
    (kind == "input").then_some(NodeSpec { inputs: &[], outputs: &["out"] })
})?;
assert_eq!(patch.nodes[0].alias, "source");
assert_eq!(patch.outputs, [0, 1]);
# Ok::<(), wavegraph_compiler::CompileError>(())
```

## License

The Rust code is licensed under either of

- [Apache License, Version 2.0][apache]
- [MIT License][mit]

at your option.

### Contribution

Unless you explicitly state otherwise, you license any contribution you
intentionally submit for inclusion in this work (as defined in the Apache-2.0
license) under both licenses above, without additional terms or conditions.

[render]: https://github.com/wavegraph-audio/wavegraph/blob/main/wavegraph-compiler/tests/render.rs
[tr909-wg]: https://github.com/wavegraph-audio/wavegraph/blob/main/instruments/wavegraph-909/tr909.wg
[stereo]: https://github.com/wavegraph-audio/wavegraph/blob/main/wavegraph-compiler/tests/fixtures/stereo.wg
[grammar]: https://github.com/wavegraph-audio/wavegraph/blob/main/wavegraph-compiler/GRAMMAR.md
[crate-badge]: https://img.shields.io/crates/v/wavegraph-compiler?logo=rust
[crate]: https://crates.io/crates/wavegraph-compiler
[docs-badge]: https://docs.rs/wavegraph-compiler/badge.svg
[docs]: https://docs.rs/wavegraph-compiler/
[ci-badge]: https://github.com/wavegraph-audio/wavegraph/actions/workflows/wavegraph-compiler.yml/badge.svg?branch=main&event=push
[ci]: https://github.com/wavegraph-audio/wavegraph/actions/workflows/wavegraph-compiler.yml
[chat-image]: https://img.shields.io/badge/discord-join_chat-blue.svg
[chat-link]: https://discord.gg/bq8NYQWzm5
[apache]: https://github.com/wavegraph-audio/wavegraph/blob/main/wavegraph-compiler/LICENSE-APACHE
[mit]: https://github.com/wavegraph-audio/wavegraph/blob/main/wavegraph-compiler/LICENSE-MIT
