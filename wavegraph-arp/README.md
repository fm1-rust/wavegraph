# wavegraph-arp

[![crates.io][crate-badge]][crate]
[![docs.rs][docs-badge]][docs]
[![Build status][ci-badge]][ci]
[![Project Chat][chat-image]][chat-link]

A sample-clocked MIDI arpeggiator with one WaveGraph message inlet and one message
outlet. Route a MIDI channel to its own `Arpeggiator`, then connect the outlet
to a synth or MIDI output on that channel. The patch supplies the channel
routing. The object uses ordinary `wavegraph_core::Event<MidiMessage>` values,
requires no allocator, and can track all 128 pitches and their strike velocities.

Use `Arpeggiator::new(24_000_000, 544)` for the FM-1 clock. Call `configure`
with a `Config` and tempo in BPM. Modes are up, down, up/down, as played and
random. Steps range from quarter to thirty-second notes, with eighth- and
sixteenth-note triplets. Range is one to four octaves, and gate is 1–100%.
An octave pass skips pitches above 127. At 100% gate, note-off precedes the
next note-on at the same frame.

The first chord starts immediately. Latch holds a released chord until the
next chord begins. Controllers pass through at their input offsets. All Sound
Off and All Notes Off also clear the chord and release the generated note.
The separate `Chord` and `Clock` types support panel or MIDI input collected on
a different task from the audio clock.

`NoteLane` coordinates an arpeggiator with direct keys and a clip player. At
the start of a block, supply the arpeggio destination and whether a direct gate
would take over the clip. `select` returns the active note source and releases
the old gate on its original instrument and pitch after a bypass, reassignment
or transpose. Advance the clip with the returned ownership, then call `render`
for the frame-timed arpeggio. Across a missed block, `skip` returns the release
and advances to the next scheduled step.

For example, a host can route channel 2 into a patch and serialize its output
back onto the same channel. Frame offsets stay available to the host.

```rust
use wavegraph_arp::{Arpeggiator, Config};
use wavegraph_core::{Event, Process, ProcessContext, midi::MidiMessage};

let mut arp = Arpeggiator::new(48_000, 1).expect("audio clock");
arp.configure(Config { octaves: 2, ..Config::INITIAL }, 128);
let channel = 1; // Zero-based MIDI channel 2.
let packet = [0x91, 60, 96];
if packet[0] & 0x0f == channel {
    let note = MidiMessage::decode(packet).expect("note message");
    let input = [Event { frame: 17, port: 0, message: note }];
    arp.process(&mut ProcessContext::<_, f32> {
        frames: 128, inputs: &[], outputs: &mut [], events: &input,
        emit: &mut |e| {
            assert_eq!((e.frame, e.message.encode(channel)), (17, Some(packet)));
            Ok(())
        },
    });
}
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

[crate-badge]: https://img.shields.io/crates/v/wavegraph-arp?logo=rust
[crate]: https://crates.io/crates/wavegraph-arp
[docs-badge]: https://docs.rs/wavegraph-arp/badge.svg
[docs]: https://docs.rs/wavegraph-arp/
[ci-badge]: https://github.com/wavegraph-audio/wavegraph/actions/workflows/wavegraph-arp.yml/badge.svg?branch=main&event=push
[ci]: https://github.com/wavegraph-audio/wavegraph/actions/workflows/wavegraph-arp.yml
[chat-image]: https://img.shields.io/badge/discord-join_chat-blue.svg
[chat-link]: https://discord.gg/bq8NYQWzm5
[apache]: https://github.com/wavegraph-audio/wavegraph/blob/main/wavegraph-arp/LICENSE-APACHE
[mit]: https://github.com/wavegraph-audio/wavegraph/blob/main/wavegraph-arp/LICENSE-MIT
