# WaveGraph DJ

A single-window desktop MP3 player with deck A on the left, deck B on the
right and the track library underneath. Between the decks, A’s waveform
scrolls directly above B’s. The white line marks the current position on
both decks. The two seconds to its right show what is coming up, so kicks
that will hit together line up vertically.

With Rust 1.100 or later, start the app from the repository root.

```sh
cargo run --locked -p wavegraph-dj -- ~/Music
```

The path is optional. **Open folder** scans a directory and its subdirectories
for MP3s. The library displays the ID3 title, artist and album, with the
filename as a fallback title. You can also pass an individual MP3 on the
command line.

The [Linux build workflow](../.github/workflows/wavegraph-dj.yml) lists
the required ALSA, font and window-system development packages.

1. Drag an MP3 from your file manager or a track from the library onto the
   left deck (A) or right deck (B). You can also select a row and click
   **Load A** or **Load B**. The track loads at the beginning, ready to play.
   The other deck keeps its position and transport state.
2. Click **Play** to start and **Pause** to hold the current position.
   Click the small full-track overview on either deck to seek, including while paused.
   **Stop** returns that deck to the beginning.
3. For **instant doubles**, drag the title of a loaded track onto the opposite
   deck. A playing track continues on both decks from the same audio frame.
   A paused track copies its cue position. You can then seek, pause, or stop
   either deck independently.
4. Drag the crossfader to blend the decks. The system default audio output
   receives the stereo mix.

The desktop app decodes a loaded track to PCM in memory on a background
thread. The decoder caches both a full-track overview and a peak envelope
for the scrolling display. Each detail peak covers 128 stereo frames on the
playback clock, so both lanes use the same time scale across source sample rates.
The display groups peaks at the screen’s physical pixel density. GPUI draws
each waveform as a filled, antialiased path through those peaks.
The audio worker runs two WaveGraph stereo samplers through the routing in
[decks.wg](src/decks.wg), then sends the mix through
`wavegraph::SystemOutput`.

The workspace pins GPUI to its upstream Git revision. That revision includes
the [Core Foundation dependency fix](https://github.com/zed-industries/zed/pull/61089)
needed to resolve the DJ app and the FM-1 USB tools together.
