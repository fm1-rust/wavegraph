# WaveGraph 303 for VIBE FM

[![Build status][ci-badge]][ci]

Play one monophonic WaveGraph 303 on the VIBE's 480 × 320 display.
The silver 303 panel shares its dial, palette and Orbitron lettering with the FM-1.
The four top encoders sit above a live oscilloscope of the bass voice.
The synth and optional CV/gate outputs follow the most recently held
note. Overlapping notes slide. Velocities of 100 or higher add accent.

## Play

Open the [VIBE FM Playground][playground]. In the top bar, click the firmware
picker (the current instrument or **Choose a firmware**). Scroll to the
bottom, click **+ Load your own .wasm**, and select `wavegraph-303.wasm`
from your downloads. If you have the ZIP, extract the Wasm first. The
display shows the **TB-303** and **Bass Line** wordmarks.
Click the device to focus it, then hold **1** on your computer keyboard to
sound the first pad (C2). Turn **CUTOFF** while the note is held.
In the [VIBE FM desktop plugin or standalone host][plugin], drop
`wavegraph-303.zip` onto the plugin window.

| Control | Action |
| --- | --- |
| Keys, pads or MIDI notes | Play. Key 0 starts at C3 (MIDI 48), pad 0 at C2 (36). Releasing the newest note returns to the previous held note. |
| − / + | Shift the VIBE keys by an octave. |
| Encoders 1–4 | Cutoff, resonance, envelope amount, decay. Touch-enabled hosts also accept vertical drags in the dial columns. |
| F1 | Toggle pitch CV and gate output. It starts off. |
| STOP | Silence the voice, forget held notes and lower the gate. |
| HOME / RETURN | Open the control guide / return to the instrument. |

On the VIBE Box, the host's SHIFT + K1–K6 play keys also generate notes.
To inspect the virtual outputs, enable F1 and open the Playground's
rear panel. With C2 held, pitch is 0 V and the gate is high. The C an
octave higher gives 1 V. MIDI notes 36–96 span 0–5 V in semitone steps.
Notes outside that range still sound internally and lower the external
gate. Releasing the last note holds the pitch and lowers the gate.

CV carries pitch and the gate stays high across overlapping notes.
Accent and slide shape the internal voice.

## Build

Use Rust 1.100.1, Zig 0.13.0 and the `zip` command. From the WaveGraph
repository root:

```sh
rustup toolchain install 1.100.1 --profile minimal --target wasm32-unknown-unknown
git clone https://github.com/Vibe-FM-SDK/vibe-fm-sdk.git ../vibe-fm-sdk
git -C ../vibe-fm-sdk checkout --detach 1c7b938cc89b9ac505b376161244a4d4249eefec
RUSTUP_TOOLCHAIN=1.100.1 VIBE_SDK_DIR=../vibe-fm-sdk ./wavegraph-vibefm/build.sh
```

Find `wavegraph-303.wasm` and `wavegraph-303.zip` under `target/vibefm/`.
Set `ZIG` to the Zig executable or `CARGO_TARGET_DIR` to another build
directory if needed. The pinned compiler accepts Wasm atomics with an
unstable-feature warning. VIBE's audio and display flows share memory.

## Implementation

The C SDK supplies the VIBE protocol entry points and buffers. Rust owns
the instrument callbacks. The display implements `embedded_graphics::DrawTarget`
over the borrowed RGB565 pixels, paints each `wavegraph_ui::Dial` through
`Embedded`, and renders the same packed two-bit glyphs and wordmarks as the FM-1.
The VIBE scales these masks at draw time and blends their coverage into the silver faceplate.

The event flow tracks held notes by source, MIDI channel and pitch. It
updates CV/gate and publishes the four controls and the active note in
atomic words. The audio flow owns one `wavegraph_303::Tb303`, reads the
latest state at block boundaries and renders at the host's sample rate.
Fast input changes within one block can coalesce. The audio callback publishes
complete 128-point windows from `wavegraph_ui::TriggeredSweep` for the display
without waiting for a redraw.

Run the Rust tests and the SDK checker (Node.js plus WABT) from the
WaveGraph repository root:

```sh
cargo test --locked -p wavegraph-vibefm
node ../vibe-fm-sdk/tools/vibe-check.mjs target/vibefm/wavegraph-303.wasm \
    --manifest wavegraph-vibefm/firmware.json
```

The 303 voice descends from theotherson's CHOMPI x0x. The [notices](NOTICES)
and SDK license and font notices accompany the plugin bundle.

[ci-badge]: https://github.com/wavegraph-audio/wavegraph/actions/workflows/wavegraph-vibefm.yml/badge.svg?branch=main&event=push
[ci]: https://github.com/wavegraph-audio/wavegraph/actions/workflows/wavegraph-vibefm.yml
[playground]: https://play.thefirmwarehub.com/
[plugin]: https://thefirmwarehub.com/convert/#plugdl
