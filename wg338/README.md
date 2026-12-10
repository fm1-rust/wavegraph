# WG-338

[![Build status](https://github.com/wavegraph-audio/wavegraph/actions/workflows/wg338.yml/badge.svg?branch=main)](https://github.com/wavegraph-audio/wavegraph/actions/workflows/wg338.yml)

Play two 303 bass lines and six-voice 808 and 909 drum kits in a single
window. The rack starts with the [3389 patch](../wavegraph/patches/3389.wg) at
122 BPM with the transport stopped at 1.1.1. Choose starting patterns, then
press Space or click the green transport button to play. The master oscilloscope
shows about 23 ms of the stereo mix summed to mono. The adjacent L/R meters show
the two output channels independently. Each instrument also has its own scope
directly below its level meter. Both tap the channel after its inserts and
before its volume fader, so you can see a bass line or drum hit with its
fader all the way down.

Each silver 303 has Tune, Cutoff, Resonance, Env Mod, Decay and Accent
across the top. Beside the pitch keyboard, the three-position Muffler shapes
peaks before the OVERDRIVE stage. Sixteen round red LEDs show the input
level. The scope traces are red and rose on the two bass lines, amber on the
808 and orange on the 909. On the 808, four groups of colored keys sit on a
charcoal panel. The 909 uses orange indicators on ivory.

Click **PRESETS** below either 303 name to browse the seven FM-1 sounds.
Click a row to recall its voice, both inserts, echo send and gates, and slicer
on that channel. The button shows the last recalled sound. Pump Panel uses
its hard saturator here. The FM-1 also has a dedicated parallel stereo return.
With a bass track selected, **P** opens its picker. Use the arrow keys and
**Enter** to recall a sound or **Escape** to cancel. After recall, the list
closes and the button lights up beside **SELECTED**. Press **↑** or **↓** to
load the neighboring sound on that 303, even during playback. **Enter** reopens
the list. Press **Escape** or click elsewhere to return to editing.

Drag the **LEVEL** fader beside a drum name to mix that voice. The left end
mutes it, the center tick is unity, and the right end adds nearly 6 dB.
The instrument's **VOL** fader sets the level of the whole kit.

Resize the window to zoom the entire rack. Knobs stay round, steps keep
their proportions, and the vector artwork is drawn at the display's
resolution. In a tall window the master waveform grows into the extra
height. In a wide window the rack gains room for audio monitoring beside
the instruments, and the master mixer faders gain travel. The transport
and footer stay at the window edges.

The 808 and 909 start at the same height, with more space than either 303.
Drag the grip below an open instrument to trade height with the next open
instrument. Each faceplate zooms inside its frame. To fold one, drag the
grip past its playable minimum by one gutter width, or click the triangle
at the left of its faceplate. Pulling the grip back before releasing
undoes the fold. The performance strip keeps its knobs,
volume fader, pattern bank and running step overview. Click the triangle
again to reopen it. Folding all four instruments gives the master scope
the space below the strips.

When the full rack would fit at less than 70% of its design size in desktop
points (about 885 × 565), all four instruments switch to performance strips
together. Enlarge the window to restore the previous folds and divider
positions.

## Mixer and effects

The rack starts with **MASTER FX** lit and the master devices open across
the bottom. Click **FX** on any instrument, including a folded one, to
show its devices while the sequencer stays playable. Click the lit FX
button to return to the step and scene controls.

| View | Controls |
| --- | --- |
| Master → Devices | Reverb decay and return. Delay feedback, return and beat or millisecond timing. Three-band EQ. Stereo-linked compression with threshold, ratio, makeup, limiter ceiling and a gain-reduction meter. The output fader controls both speakers after the limiter. |
| Master → Mixer | Four channel faders, audio mutes and independent post-fader reverb and delay sends. Muting a channel silences its dry signal and both sends. Its clip keeps running and existing tails ring out. |
| Instrument → Inserts | Two serial slots, followed by the channel fader and both sends. Each slot can hold a saturator, sidechain compressor, phaser, flanger, chorus or three-band EQ. Click the slot's arrows to change the device, or its ON button to bypass it. |
| Instrument → Beat FX | Choose Echo, Flanger, Filter or Slicer. Click the sixteen cells to gate the echo send, retrigger the filter or open the slicer. The filter offers eight factory rhythms with accented triggers. |

Both 303s start with **Sidechain** keyed by **909 kick**, at 75% depth and
a 180 Hz crossover. Open **FX → Inserts** on TB-303 A (slot 2) or TB-303 B
(slot 1). On pattern 01, turn A’s **Depth** down to 0% and back to 75% to
hear the low bass dip on each kick with the same makeup gain. The upper line
mostly plays between kicks. Each slot can also key from its own signal, the
808 kick or either full kit. The detector taps each kit before its channel fader.

Drag knobs vertically. Hold Shift for fine adjustment. On a stepped
control, click the arrows to change the value. Delay divisions count
quarter-note beats, so **3/4** gives a dotted eighth. **FREE** keeps the
delay time fixed as the tempo changes. The Beat Echo page uses the shared
delay and the selected track's send gate. Closing **INPUT OPEN** lets the
repeats ring out. Mixer and effect edits last for the session.

ReBirth placed a delay send on each mixer channel and routed its distortion,
pattern filter and compressor in series. The fold-away device panel takes
its cue from Live's track Device View. [ReBirth operation manual, p. 58](https://www.deepsonic.ch/deep/docs_manuals/propellerhead_rebirth_rb338_v2.01_manual.pdf#page=58) · [Live Device View](https://www.ableton.com/en/manual/working-with-instruments-and-effects/#device-view)

## Pattern banks

Each instrument has a two-row grid of sixteen numbered buttons on the right.
The filled highlight marks the sounding pattern and an underline marks a queued
one. With the transport stopped, the highlight follows the pattern open for editing.
All four start on **1 · Acid Groove**. Before the first Play, a selection opens
for editing and will sound on the first downbeat. While playing, choose a
number to queue that clip for the next bar. The changed instrument starts at
its own bar one while the other three keep their place. Choose a different
number to replace the queued clip, or the sounding number to cancel. While paused, a selection
opens for editing immediately. The arrows let you edit any bar. Resuming
keeps queued launches on the next bar. Restarting plays the selected clips
together from their first step.

Turn on **PATTERN KEYS** beneath **MASTER FX** to launch patterns from the
keyboard. **⌘G** on macOS or **Ctrl+G** on Windows and Linux toggles the same
button. Each instrument has a physical keyboard row, independent of which
step you last edited. These are the key positions on a US keyboard, from
slot 1 through slot 8. Hold **Shift** on any row for slots 9 through 16.

| Instrument | Keys for patterns 1–8 |
| --- | --- |
| TB-303 A | `1 2 3 4 5 6 7 8` |
| TB-303 B | `Q W E R T Y U I` |
| TR-808 | `A S D F G H J K` |
| TR-909 | `Z X C V B N M ,` |

For example, **S** selects 808 pattern 2 and **Shift+S** selects pattern 10.
Pattern Keys starts off so **A** and **S** are available for accent and slide
when editing steps. The four keyboard rows come from ReBirth. [ReBirth RB-338 Operation Manual, pp. 223–224](https://www.deepsonic.ch/deep/docs_manuals/propellerhead_rebirth_rb338_v2.01_manual.pdf#page=224)

| Slot | FM-1 pattern | Bars |
| --- | --- | ---: |
| 1 | Acid Groove | 4 |
| 2 | Undertow | 2 |
| 3 | Jack Track | 1 |
| 4 | Negative Space | 2 |
| 5 | Acid Trip – Pulse | 1 |
| 6 | Acid Trip – Full Kit | 1 |
| 7 | Acid Trip – Break | 2 |
| 8 | Devil Fish | 1 |
| 9 | Cold Start | 1 |
| 10 | Fourth Floor | 1 |
| 11 | Half Step | 1 |
| 12 | Snare Pressure | 1 |
| 13 | Ride In | 1 |
| 14 | Side Street | 1 |
| 15 | Back Room | 1 |
| 16 | Last Train | 1 |

The rack and the FM-1 use the same low and high 303, 808 and 909 MIDI clips. The
editor shows one bar at a time. Edits stay with their instrument, slot and
bar for the session, including when you switch away and come back.
Slots 5–13 include parts from **Acid Trip** and **Devil Fish** by verytired. The source
notes and MIT notice accompany the factory clips. Run `wg338 --pattern-credits`
to read the notice in the built application. [Factory MIDI sources](../wavegraph-patterns/midi/)

## Scenes and performance takes

Click the lit **MASTER FX** button to reveal the step and scene controls.
Scenes **A–D** remember each lane's selected clip and sequencer enable.
Click a scene to launch all changed lanes on the next bar; shift-click to
store the current combination. Unchanged lanes keep their place in their
own clips. The lane buttons mute the sequencers without changing mixer levels.

Click **REC** to start a performance take. A stopped transport starts; a paused
transport resumes. Recording begins at the next downbeat and stores the scene
launches that actually sound, so several requests within a bar record only the
last one. Click **REC** again to finish, or let the take fill its 32 bars.
The opening clip and mute combination is preserved even when it differs from
all four stored scenes.

Click **LOOP** to play the take. A live scene launch overrides the current bar;
playback rejoins the take at its next recorded launch and restores its opening
combination on every wrap. Turn LOOP off before recording another take. Pause
holds the arrangement position; restarting returns to its first bar. The
readout beside LOOP shows the current bar and take length. These controls use
the same `wavegraph-sequencer` arrangement player as the FM-1.

## Run

Download the archive for your platform from the
[WG-338 releases](https://github.com/wavegraph-audio/wavegraph/releases?q=WG-338).
On Windows, unzip it and run `wg338.exe`. On macOS, choose
`aarch64-apple-darwin` for Apple Silicon or `x86_64-apple-darwin` for
Intel, unzip it and open `WG-338.app`. The Mac bundles are ad-hoc signed
and have no Apple notarization. On x86-64 Linux, extract the tarball and
run `./wg338`. The Linux build uses Ubuntu 24.04.

To build the desktop app from crates.io, run `cargo install --locked wg338`.
Version 0.0.1 is the earlier command-line preview.

From the workspace checkout, run

```sh
cargo run --release --locked -p wg338
```

The desktop application uses the default output device on macOS, Windows and
64-bit Linux. On Debian or Ubuntu install `libasound2-dev` and `pkg-config`
before building. The graphics backend uses Metal, Direct3D 12 or Vulkan.

Cargo builds use the WG-338 icon in the macOS Dock, on the Windows executable
and taskbar, and on X11 windows. On Linux, register the executable with your
application menu so Wayland can find its icon, including when you launch it
from a terminal. From a checkout, run

```sh
cargo run --release --locked -p wg338 -- --install-desktop-entry
```

An installed binary accepts the same flag. It writes a desktop entry pointing
to that executable and a scalable icon under `$XDG_DATA_HOME` (by default
`~/.local/share`). Run it again if you move the executable.

On macOS, to give a local release build a Finder icon as well, run

```sh
cargo build --release --locked -p wg338
wg338/release/bundle-macos.sh target/release/wg338 target/release/WG-338.app
```

To try the editor with silent, clocked DSP, run

```sh
cargo run --release --locked -p wg338 -- --headless-audio
```

With `--timings`, the app reports elapsed time from entry to splash submission,
rack preparation, and the first rack frame. Every 240 presented frames and on clean
exit, it also reports p99 drawable acquisition, CPU draw and submit, and time
from the oldest pending input to submission. Measuring physical display latency
requires compositor feedback or an external measurement.

## Controls

| Gesture | Action |
| --- | --- |
| F11 / Escape | Toggle full screen / leave full screen |
| Space or the green ▶ Ⅱ button | Start playback, pause, or resume at the held position. The button lights when the output accepts playing audio. |
| Shift-Space or Shift-click the transport | Restart all four selected clips at step one |
| Tempo − / + | Change tempo by 1 BPM, or 10 BPM with Shift |
| Drag a knob vertically | Adjust the parameter. Hold Shift for finer adjustments. |
| Drag VOL | Adjust the channel's mixer level |
| P on a selected 303 | Open its preset menu. Use ↑ and ↓ to browse, Enter to load, or Escape to cancel. |
| ↑ / ↓ with the preset button selected | Load the previous or next sound on that 303. Enter reopens the menu. Escape returns the arrows to the sequencer. |
| Click SAW / SQR | Switch that 303's oscillator waveform |
| Click MUFFLER OFF / 1 / 2 | Bypass, round the strongest peaks, or catch more of each accent before OVERDRIVE |
| Click or drag along a 303's numbered steps | Choose the step to edit |
| Press a 303 pitch key | Write that pitch into the selected step |
| Press Rest, Accent or Slide | Edit the selected step on that 303 |
| Click or drag across a drum lane | Paint hits from an empty cell or erase from an occupied cell |
| Tab / Shift-Tab, Left / Right | Select an instrument and a step |
| Up / Down | Transpose a bass step by a semitone, or select a drum lane. Shift transposes by an octave. |
| Enter or Delete | Toggle or clear the selected note or hit |
| Shift-click, or A with Pattern Keys off | Change accent on a 303 or 808 step. On the 808, a brighter amber LED marks an accented hit. |
| S with Pattern Keys off | Slide into the following 303 step when it has a note, including from step 16 to step 1 |

Pattern and mixer edits last for the session. Relaunching loads the factory rack.

To build a bass line, choose a numbered step and press a pitch key. Use the
octave buttons to reach pitches outside the displayed octave. The Accent
button marks an individual note. The Accent knob sets how strongly the synth
responds to all accented notes on that bass line.

Some factory clips automate the 303 knobs. Moving a knob takes over that
parameter for the current clip, including its repeats. The other automation
lanes keep playing. A pause preserves the override. Changing clips or
restarting playback releases it.

## Architecture

The first native window paints the WaveGraph wordmark and boot waveform with
the WG-338 version. The build embeds 1× and 2× artwork as runs of pixels so
the lettering stays sharp on Retina displays. After the window submits its
first paint, the audio host and GPU renderer initialize
in parallel. The rack window opens as soon as setup is complete and the splash
has been visible for one second. The first rack frame dismisses the splash.

The window uses `Host::start_with_pattern_banks` to start the
[WaveGraph host](../wavegraph/README.md) and obtain an in-process editor.
The host keeps the audio stream open while the sequencer is stopped. Its DSP
thread applies edits and transport commands in order at the next block it
renders. For each frame, the window reads one snapshot of the latest PCM
block accepted by the output. The transport lamp, playhead, pattern lights
and meters all use that snapshot. Device buffering can put them ahead of the
speakers.

The panel draws with a Vello GPU backend for [wavegraph-ui](../wavegraph-ui/).
The renderer retains each instrument's paths and lettering and caches the
static rack in a GPU texture. A proportional window resize scales that image
in one draw. When the master bus changes shape or a divider moves, the GPU
samples each instrument's rectangle from the same texture and the renderer
draws the responsive controls at their new bounds. Once the drag settles,
the renderer draws the vectors at the final pixel resolution. A pattern edit
refreshes the affected instruments and reuses the other faceplates. A second
GPU texture holds the rack with its knob pointers, faders, and readouts
during playback. A stopped rack can present an isolated edit directly from
the backdrop.
When a value changes, the renderer restores that area's background and
draws its new value. Playback adds the playhead, meters, and five scope
traces to the finished rack. Each scope has
its own rising-edge trigger and retains the minimum and maximum sample in
each pixel column. A GPU shader draws all five traces over the Vello rack.
It measures the distance to nearby waveform segments in screen pixels so
steep attacks keep their width and their joins stay smooth. Where several
samples share a pixel, it fills the band between their peaks.
The small displays use fixed vertical magnification (4× for bass, 2× for
drums). The meters retain their 48 dB scale.
After a pause, the scopes and meters follow the instrument and effect tails.
The window sleeps once they settle below display resolution for one echo
interval. An idle window uses the host's Tokio runtime to wake on a transport
change or a visible signal. Silent blocks leave it asleep.

### Audio and display timing

Mixxx tracks the interval from the audio callback to the DAC and calculates
which sample its waveform should show at the next vertical refresh. Godot
similarly accounts for time since the last mix and output latency when driving
visuals from music. A next step for WG-338 is to timestamp output blocks with
CPAL's predicted playback time, then choose the transport state that will be
audible when the frame appears. Keeping recent block positions would preserve
step, pause and clip-launch boundaries. [Mixxx implementation](https://github.com/mixxxdj/mixxx/blob/b4c56cd08cabbdab3662178ce5eac29dcd35ee02/src/waveform/visualplayposition.cpp) · [Godot audio synchronization](https://docs.godotengine.org/en/stable/tutorials/audio/sync_with_audio.html) · [CPAL output timestamps](https://docs.rs/cpal/0.18.2/cpal/struct.OutputStreamTimestamp.html)

The rack requests one frame of presentation latency and acquires its drawable
before sampling the audio state. A deeper GPU queue can help meet refresh
deadlines while increasing visual latency, a tradeoff also exposed by mpv.
Presentation feedback, where available, can measure the gap between GPU
submission and display. [mpv swapchain depth](https://mpv.io/manual/master/#options-swapchain-depth) · [Vulkan presentation timing](https://docs.vulkan.org/refpages/latest/refpages/source/VK_EXT_present_timing.html)

## License

The application code is available under the [Apache License, Version 2.0](LICENSE-APACHE)
or the [MIT License](LICENSE-MIT).

The embedded Ubuntu Light typeface from `epaint_default_fonts` is distributed
under the [Ubuntu Font Licence 1.0](Ubuntu-FONT-LICENSE.txt).

The transport title uses outlines of Matt McInerney’s Orbitron Medium and Bold.
[Font source and license](https://github.com/theleagueof/orbitron/tree/13e6a5222aa6818d81c9acd27edd701a2d744152)

### Synchronize with an FM-1

Connect an FM-1 running WaveGraph firmware with bank sync support by USB.
Back up the FM-1 before installing new firmware. Installation restores
the factory bank. This version can receive edits from the eight-slot firmware
when its original eight clips per instrument match. Sending requires the
same sixteen-slot factory bank on both devices.

**Receive from FM-1** loads the device's last saved sequence bank into
WG-338. Save on the FM-1 first to include hardware edits. **Send to FM-1**
replaces the two bass banks, the 808 bank, the 909 bank and all four scenes
on the device. Stop the FM-1 and save pending edits before sending. The
remaining instrument banks stay on the FM-1.

Each scene stores a clip selection and a sequencer enable for each of the
four lanes. Click a scene to launch it on the next bar, or shift-click to
store the current combination. The lane buttons enable and mute sequencer
lanes. Receiving also carries the FM-1's complete recorded take, including
its opening scene and up to 32 bars of launches and holds. WG-338 can replay
that take or record a replacement; Send returns the received or newly recorded
take to the FM-1. A fresh desktop session without a take preserves the device's
take. Finish recording before transferring a bank. Individual arrangement
bar editing remains available on the FM-1.

WG-338 discovers the MIDI
port when a transfer starts. Set `WG338_FM1_PORT` to an exact MIDI port
name to select a device explicitly.

## Releases

Each desktop release includes a GitHub build attestation for the four
archives, the four executables inside them, and `SHA256SUMS`. Download the
Sigstore bundle alongside the archive. To check an Apple Silicon download,
set `version` to the release version and `repo` to the repository that
built it. Builds made before the transfer use `fm1-rust/wavegraph`.

```sh
version=0.1.2
repo=wavegraph-audio/wavegraph
gh attestation verify "wg338-$version-aarch64-apple-darwin.zip" \
  --bundle "wg338-$version.sigstore.json" \
  --repo "$repo" \
  --signer-workflow "$repo/.github/workflows/release-wg338.yml" \
  --source-ref "refs/tags/wg338/v$version"
```

The same command accepts an extracted executable, such as `wg338.exe` or
`WG-338.app/Contents/MacOS/wg338`.

On crates.io, configure the `wg338` trusted publisher for
`wavegraph-audio/wavegraph`, workflow `release-wg338.yml`, environment `publish`.
Publish new versions of the rack's dependencies in dependency order. Cargo
resolves the source package against crates.io, so wait for each prerequisite
to appear there before tagging its dependents.

For a desktop release, update the version in `wg338/Cargo.toml` and the
workspace lockfile, and add a matching section to `wg338/CHANGELOG.md`.
Push a tag matching the package version, such as `wg338/v0.1.2`.
The **Release WG-338** workflow runs the tests and the archived executables
on Windows x64, Linux x64 and Intel macOS. The Intel Mac also cross-compiles
the Apple Silicon app and its test binary. It checks the Mach-O architecture
and code signature of each Mac app after unzipping it. Running the Apple
Silicon build requires an Apple Silicon Mac.
On a release tag, the workflow verifies the source package against crates.io
and publishes it as soon as that check passes. In parallel, it builds the
binaries and verifies their attestations against the workflow, tag and source
commit before publishing the GitHub release.
The GitHub release includes the archives, checksums and Sigstore bundle.
The workflow downloads the public assets and checks them against the signed
checksums. **Run workflow** on a branch builds the archives and verifies
the source package ahead of tagging.

Workspace and packaged builds compile the rack's four banks from the editable
MIDI files in `wavegraph-patterns`. USB sync uses the fingerprint of the full
FM-1 factory image, including its six additional banks.

The desktop splash uses exports of the [project wordmark](../assets/wavegraph-wordmark.svg).
After editing the SVG, run `assets/render.sh` from the repository root with
Inkscape and ImageMagick. Ordinary builds use the packaged artwork.
