# Bundled cymbals

Kevin B. (Fugue State Audio) synthesized these three hits for the `x0xproc1`
kit in the [Stargate sample pack][kit]. His [contributor notes][notes] identify
its drum kits as original synthesis. The pack dedicates the samples to the
public domain under [CC0 1.0][license], including use in other instruments.

| WaveGraph voice | Upstream stereo WAV | Frames at 44.1 kHz | Mono PCM bytes |
| --- | --- | ---: | ---: |
| Closed hi-hat | `hihats/x0xproc1-hatclsd.wav` | 8,476 | 16,952 |
| Open hi-hat | `hihats/x0xproc1-hatopen.wav` | 23,223 | 46,446 |
| Ride | `cymbals/x0xproc1-ride.wav` | 42,363 | 84,726 |

The source WAVs are 24-bit stereo PCM. The conversion averages the channels
and applies a gain of 0.4 to leave room for overlapping hits in the mono mix. It
preserves each complete take at its original rate. To reproduce a clip, run
this command with the corresponding input and output paths.

```sh
ffmpeg -i INPUT.wav -af 'pan=mono|c0=0.2*c0+0.2*c1' -c:a pcm_s16le -f s16le OUTPUT.s16le
```

## Compare cymbals on the same pattern

To hear what the recording contributes, change only the three clips. The
`cymbals` example keeps the synthesized kick, snare, clap, and hat choke
rule the same. Give it a closed hat, an open hat, and a ride WAV, in that
order. The example uses FFmpeg to convert each file to mono at 44.1 kHz.

```sh
cargo run -q -p wavegraph-909 --example cymbals -- ch.wav oh.wav ride.wav |
  ffplay -autoexit -nodisp -f s16le -sample_rate 44100 -i -
```

[Janne G:son Berg's TR-909 recordings][jgb] include examples of the
hardware hats and ride. Altemark lists these recordings under CC BY 4.0.
[Freesound's FAQ][faq] discusses the underlying Roland hi-hat and cymbal
ROM waveforms separately.

The example also accepts an extracted copy of [AudioRealism's TR-909
pack][pack]. With one directory argument, it loads the individual-output
takes with closed-hat decay, open-hat decay, and ride tune each set to 50%.
The pack's `Readme.txt` requires permission to redistribute individual hits.

```sh
cargo run -q -p wavegraph-909 --example cymbals -- "$HOME/Downloads/TR-909-44.1kHz-16bit" |
  ffplay -autoexit -nodisp -f s16le -sample_rate 44100 -i -
```

[jgb]: https://freesound.org/people/altemark/packs/1643/
[faq]: https://freesound.org/help/faq/#what-sounds-are-legal-to-put-on-freesound
[pack]: https://audiorealism.se/TR-909-SamplePack.html
[kit]: https://github.com/stargatedaw/stargate-sample-pack/tree/dbfd6ec52d4ed53b60bdbea5fc6adf295127c027/stargate-sample-pack/fugue-state-audio/drums
[notes]: https://github.com/stargatedaw/stargate-sample-pack/blob/dbfd6ec52d4ed53b60bdbea5fc6adf295127c027/stargate-sample-pack/fugue-state-audio/readme.md
[license]: https://github.com/stargatedaw/stargate-sample-pack/blob/dbfd6ec52d4ed53b60bdbea5fc6adf295127c027/LICENSE
