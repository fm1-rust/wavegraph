# wavegraph-303

[![crates.io][crate-badge]][crate]
[![docs.rs][docs-badge]][docs]
[![Build status][ci-badge]][ci]
[![Project Chat][chat-image]][chat-link]

A heap-free, `no_std` bass voice for WaveGraph, modeled on the Roland TB-303.
Follow one note from its pitch control voltage to the output, then open the
rustdoc at any stage to see how the circuit becomes code.

![A Roland BA662A amplifier chip surrounded by resistors and capacitors on an x0xb0x board][vca-photo]

The long black chip in the center is the BA662A, the voltage-controlled
amplifier at the end of the 303 voice. David A. Riggs photographed this one
in his x0xb0x, a DIY reproduction. [*BA662A*][photo], [CC BY-SA 2.0][photo-license].

## Follow a note

1. **Pitch and waveform.** A note sets the oscillator's pitch voltage. During
   a slide, C35 lets the voltage approach the next pitch gradually. The
   oscillator repeatedly discharges and recharges C33 to make a ramp. The
   waveform switch selects that ramp or the pulse shaped by Q8.
   [Oscillator and glide][oscillator]
2. **Diode ladder.** The waveform enters at transistor pair Q12. The cutoff
   control changes the current through the ladder, which changes how fast its
   capacitors charge. Resonance feeds part of the output back to the input.
   [From the schematic to four digital poles][ladder]
3. **Gate and accent.** Play the same accented note three times with the
   resonance up. Each sweep can reach higher because C13 still holds charge
   from the previous accent. The gate and accent also shape how loudly the
   filtered note comes through the BA662A. [Why repeated accents squelch harder][envelopes]
   · [Filter output and VCA][vca]
4. **WaveGraph output.** The amplified note passes through the optional
   [Devil Fish-inspired Muffler][muffler] and [post-VCA overdrive][drive],
   then the final output trim. A host can also send it to a separate
   [stereo plate reverb][reverb].

Use the [Roland service schematic, p. 5][schematic] to follow the component
labels on the original instrument.

## Play and control the model

Start with the [playable Rust example][docs] or [schedule notes within an
audio block][instrument]. The [factory sounds][presets], [editable programs
and automation][performance], [faceplate controls][ui], and [TB-03 MIDI
mapping][tb03] describe how a host drives the same voice. To read everything
locally, run `cargo doc -p wavegraph-303 --all-features --open`.

## Credits and license

The bass voice and plate reverb are adapted from [CHOMPI x0x][upstream-dsp].
The Rust code is distributed under the [MIT License][license].

[oscillator]: https://docs.rs/wavegraph-303/latest/wavegraph_303/struct.VoiceParams.html#oscillator-and-glide
[ladder]: https://docs.rs/wavegraph-303/latest/wavegraph_303/struct.VoiceParams.html#diode-ladder-filter
[envelopes]: https://docs.rs/wavegraph-303/latest/wavegraph_303/envelopes/index.html#why-repeated-accents-squelch-harder
[vca]: https://docs.rs/wavegraph-303/latest/wavegraph_303/struct.VoiceParams.html#from-the-filter-to-the-vca
[muffler]: https://docs.rs/wavegraph-303/latest/wavegraph_303/enum.Muffler.html
[drive]: https://docs.rs/wavegraph-303/latest/wavegraph_303/struct.Tb303.html#method.overdrive
[reverb]: https://docs.rs/wavegraph-303/latest/wavegraph_303/reverb/
[instrument]: https://docs.rs/wavegraph-303/latest/wavegraph_303/struct.Tb303.html#playing-a-timed-patch
[presets]: https://docs.rs/wavegraph-303/latest/wavegraph_303/presets/
[performance]: https://docs.rs/wavegraph-303/latest/wavegraph_303/struct.Performance.html
[ui]: https://docs.rs/wavegraph-303/latest/wavegraph_303/ui/
[tb03]: https://docs.rs/wavegraph-303/latest/wavegraph_303/tb03/
[schematic]: https://www.synfo.nl/servicemanuals/Roland/ROLAND_TB-303_SERVICE_NOTES.pdf#page=5
[photo]: https://www.flickr.com/photos/driggs/29857255/
[vca-photo]: https://raw.githubusercontent.com/wavegraph-audio/wavegraph/main/instruments/wavegraph-303/images/BA662A-x0xb0x.jpg
[photo-license]: https://creativecommons.org/licenses/by-sa/2.0/
[upstream-dsp]: https://github.com/theotherson/chompi-x0x/tree/40ec807728d4f5fbc9324d1bf41f76fb75f58854/code/src/x0x
[license]: https://github.com/wavegraph-audio/wavegraph/blob/main/instruments/wavegraph-303/LICENSE
[crate-badge]: https://img.shields.io/crates/v/wavegraph-303?logo=rust
[crate]: https://crates.io/crates/wavegraph-303
[docs-badge]: https://docs.rs/wavegraph-303/badge.svg
[docs]: https://docs.rs/wavegraph-303/latest/wavegraph_303/
[ci-badge]: https://github.com/wavegraph-audio/wavegraph/actions/workflows/wavegraph-303.yml/badge.svg?branch=main&event=push
[ci]: https://github.com/wavegraph-audio/wavegraph/actions/workflows/wavegraph-303.yml
[chat-image]: https://img.shields.io/badge/discord-join_chat-blue.svg
[chat-link]: https://discord.gg/bq8NYQWzm5
