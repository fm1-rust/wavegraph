# Two-deck playback benchmark

Measure the cadence a DJ sees while both waveforms scroll. Use a release
build of the change and its merge base on the same machine, audio output,
display, and renderer. Record both revisions, OS, GPU and driver, display
refresh, backing scale, audio sample rate and buffer size. Keep those settings
and the capture method fixed across runs. Keep the first native baseline
and its hardware configuration as a reference for future changes.

## Workload

Generate these two stereo MP3s once and reuse the same files for both builds.
Both have an onset every half second (120 BPM) and embedded cover art. The
220 Hz track decays almost to silence between beats. The 330 Hz track has a
denser waveform. Run from the repository root with FFmpeg and its MP3 encoder.

```sh
bench_dir=$(mktemp -d)
for hz in 220 330; do
    floor=0.06
    if test "$hz" = 330; then floor=0.48; fi
    ffmpeg -nostdin -loglevel error -f lavfi \
        -i "aevalsrc=($floor+(0.8-$floor)*exp(-45*mod(t\,0.5)))*sin(2*PI*$hz*t):s=44100:d=90" \
        -i assets/wavegraph-icon.png -map 0:a -map 1:v -ac 2 \
        -c:a libmp3lame -b:a 192k -c:v copy -disposition:v attached_pic \
        -id3v2_version 3 -metadata:s:v comment="Cover (front)" "$bench_dir/$hz.mp3"
done
cargo run --release --locked -p wavegraph-dj -- "$bench_dir"
```

1. Use a hardware GPU and a fixed nominal 60 Hz mode. Record the measured
   rate, including 59.94 Hz where applicable. Set the window to 1100 × 740
   logical pixels. Run at 1× and 2× backing scale (1100 × 740 and 2200 × 1480
   drawable pixels). Keep the window visible and focused.
2. Load 220 Hz on A and 330 Hz on B independently. Let analysis finish,
   center the crossfader, then start A and B from the beginning at normal
   speed. Verify both audio positions advance. Start capturing before B
   reaches five seconds. Score 1,800 refreshes (about 30 seconds) starting
   with the first appearance of the frame on screen at that audio position.
   This includes a freeze already in progress. If playback never produces
   a displayed frame, record a failure.
3. Run base, candidate, candidate, base at each scale. Use the same audio
   positions each time. Keep every valid run in the report. For changes to
   loading, analysis, input, or resizing, also capture the affected interaction
   from before the input with A playing. For example, load B, seek into it
   during analysis, and drag the window edge. Repeat the same sequence and
   offsets on both builds. Score active playback separately from idle time.

## Score frame delivery

Use display or compositor presentation feedback for the DJ window. Count a
newly displayed frame once. A refresh that repeats its drawable is a missed
refresh. Verify that the waveform advances while audio plays, since a new
drawable can still contain a stale position. On macOS, Instruments' Metal
System Trace shows display instances and skipped vsyncs in the Display track.
See Apple's
[Metal performance capture guide](https://developer.apple.com/documentation/xcode/analyzing-the-performance-of-your-metal-app).

Export the number of refreshes each displayed frame occupied, in order, as
whitespace-separated integers. One refresh is `1`, one skipped vsync is
`2`, and two skipped vsyncs are `3`. In a trace with display refresh
indices, each hold is the difference between consecutive presentations'
indices. Clip the last hold at the end of the 1,800-refresh window. Include
repeats through the end even if drawing stops.
If the recording itself ends early, record why and repeat it. A window that
stops updating while the recording continues has failed. Score each run
separately.

```sh
rustc --edition 2024 wavegraph-dj/tools/score_frames.rs -o "$bench_dir/score-frames"
"$bench_dir/score-frames" 60 < base-1x.holds
```

| Hardware acceptance criterion | Floor or limit at 60 Hz |
| --- | --- |
| Sustained delivery | At least 1,782 fresh frames in 1,800 refreshes (59.4 FPS) |
| Worst rolling 60 refreshes | At least 57 fresh frames (57 FPS) |
| Longest displayed frame | At most two refreshes (about 33.3 ms) |

The same counts apply at 59.94 Hz. The scorer accepts 59.9 through 60.1 Hz
and uses the measured rate to report FPS and milliseconds. Its exit status
is 0 for a pass, 1 for a missed budget, and 2 for invalid input. For each
revision, workload, and scale, record FPS, worst rolling delivery, p95/p99
and maximum frame intervals, missed refresh count, and pass/fail.
Link the trace or attach the holds.
A faster run cannot cancel a failure. If the base misses a floor too, report
the existing failure and keep the floor.

## Controls and music sync

For changes to controls or transport, measure input to the first displayed
response for play, pause, and seek. Check for audio underruns while the
other deck loads, and verify that the first redraw after a stall uses the
current audio position. For timing changes, use the crossfader to hear one
deck while both play. Capture the audible beat and the waveform transient
crossing the center line on a common clock near the start and end of playback
and after a seek. Report the signed offset (positive means the picture is
late), drift, and capture uncertainty in milliseconds. Investigate increased
input latency, increased beat offset, drift, or dropouts even at full FPS.

A headless software run can compare revisions on a fixed runner. Record its
renderer, refresh timer, and what was counted (for example, GPUI submissions).
Keep its results separate from the hardware floor. A missing display or audio
measurement stays unverified.

## Comparing waveform renderers

On macOS, compare two release builds of the same revision, one with the
default features and one with `--features waveform-mesh`. This keeps the
analysis, palette, and controls identical. Check the startup log for mesh
activation. Run the two-deck workload above, then seek to a distant cue,
move the channel volume during playback and while paused, and resize the
window. Check marker alignment during rapid seeks and watch quiet tails for
flicker at both backing scales.

The offscreen test exercises the same triangle pipeline and reads back pixels
to check colors, height, and buffer reuse. Run it on a machine with a Metal,
Vulkan, or DX12 adapter.

```sh
cargo test --locked -p wavegraph-dj --features waveform-mesh gpu_draw_reuses_vertices_and_scales_the_colored_envelope -- --ignored
```
