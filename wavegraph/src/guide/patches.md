Write a desktop `.wg` patch and look up its instruments and MIDI controls.

# A four-step bass line

Save this as `bass.wg`. It plays a square-wave 303 through both speakers at half gain.

```text
node acid tb303 ch=1 wave=square steps=38!,-,45,-
gain trim acid.out 64
output left trim.out
output right trim.out
```

Run `wavegraph --check bass.wg` to validate the wiring and the instrument
options. Run `wavegraph bass.wg` to hear it. In Rust, pass the source to
[`compile`](crate::compile), then pass the compiled patch and tempo to
[`check`](crate::check). The [language reference][language] covers
aliases, named connections, gains, mixes and output selection. Each host
supplies its own node catalog.

# Instruments

| Node | Signal outputs | Constructor options |
| --- | --- | --- |
| `tb303` | `out` | `wave=saw\|square`, `cutoff` (62–8000 Hz), `resonance` (0–1), `env` (0–6 octaves), `decay` (0.05–2 s), `attack` (0–0.06 s), `accent` and `overdrive` (0–1), `muffler=off\|1\|2` |
| `tr808` | `out`, `kick` | `kick_tone`, `kick_decay`, `snare_tone` and `snappy` (0–127) |
| `tr909` | `out`, `kick` | `decay` (0–100) |

All three accept a looping `steps` pattern of up to 64 sixteenths. A comma
advances one step, `-` is a rest and `!` raises a note's velocity from 88 to
116. A 303 plays one MIDI note (0–127) per step with a 50% gate. Drum steps
can combine hits, such as `36+42` for kick and closed hat. Both kits accept
36 (kick), 38 (snare), 42 (closed hat) and 46 (open hat). The 909 also accepts
35 (kick), 40 (snare), 44 (closed hat), 39 (clap) and 51 (ride).

Set `ch=1` through `ch=16` to receive live MIDI. All nodes assigned to the
same channel receive its commands. For discovery with `wr`, use an alias of
up to 32 ASCII letters and digits beginning with a letter.

| Instrument | MIDI CCs |
| --- | --- |
| `tb303` | 74 cutoff, 71 resonance, 12 envelope depth, 75 decay, 73 attack, 16 accent, 17 overdrive, 18 Muffler (0–42 Off, 43–84 position 1, 85–127 position 2), 104 tuning, 70 waveform, 102 slide |
| `tr808` | 74 kick tone, 75 kick decay, 71 snare tone, 16 snappy. CCs 20–25 set kick, snare, closed hat, open hat, clap and cowbell gain. |
| `tr909` | 75 decay. CCs 20–25 set kick, snare, clap, closed hat, open hat and ride gain. |

The six drum gains act on ringing voices as well as new strikes. A value
of 0 mutes the voice, 64 is unity, and 127 adds nearly 6 dB.

The [effects reference](crate::guide::effects) covers `strip`, `mixer4`, `reverb`,
`delay` and `master`. The [3389 rack](crate::RACK_3389) shows how to use the
isolated 909 kick as a sidechain and mix two post-fader sends back into stereo.

[language]: https://docs.rs/wavegraph-compiler/latest/wavegraph_compiler/#language
