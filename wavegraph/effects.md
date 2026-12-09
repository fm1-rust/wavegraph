# Desktop effects

Set `ch=1` through `ch=16` on an effect node to control it with `wr`.
In the REPL, `select strip1` selects that alias's MIDI channel. A toggle
uses values 64–127 for on and 0–63 for off. Nodes on the same channel
receive the same MIDI commands.

## Channel inserts and Beat FX

A `strip` has signal inputs `in` and `key` and output `out`. Connect a drum
node's isolated `kick` to `key` for sidechain compression. To self-key a
strip, connect its source to both inputs. Wire both inputs even on a bypassed
strip. The two serial inserts `slot1` and `slot2` each accept `none` (default),
`saturator`, `compressor`, `phaser`, `flanger`, `chorus` or `eq`.

`strip4` exposes four external detector inputs named `key`, `key2`, `key3`
and `key4`. Wire all four. Each compressor can select its own program or one
of those inputs at run time. The 3389 rack wires them to 909 kick, 909 kit,
808 kick and 808 kit respectively. Each slot starts with `key` selected
when loaded with a compressor.

The inserts feed a tempo-sync'd flanger, pattern filter and slicer, in that order.
Enable them in the text with `flanger=on`, `filter=on` or `slicer=on`.
Set `beats` to the number of quarter notes in one flanger sweep or sixteen-cell
filter/slicer cycle. The default is `3/4` (a dotted eighth note). For example,
`beats=4 slice-pattern=x.x.x.x.x.x.x.x.` sets eight pulses per bar. The
`filter-pattern` and `slice-pattern` options accept exactly 16 cells read left
to right, with `x` for trigger/pass and `.` for rest/mute. MIDI Start aligns the
cycles with the first sequencer step. The sweep and gate keep cycling during
stopped transport for live playing.

| Strip CC | Effect |
| --- | --- |
| 16, 17 | Slot 1 or 2 amount. Controls saturator drive, compressor depth, modulation mix or EQ mid gain according to the slot type. |
| 80, 81 | Enable slot 1 or 2. |
| 82, 83, 84 | Enable Beat FX flanger, pattern filter or slicer. |
| 85, 86, 87 | Flanger wet mix, filter envelope amount or slicer depth. |

## Mixer and Beat Echo

The `mixer4` inputs are `a`, `b`, `c` and `d`. The `dry`, `reverb` and
`delay` outputs carry the master dry sum and two independent post-fader sends.
The 3389 rack sets `levels=104,104,192,96` to specify faders in Q7 units
(unity is 128, maximum is 255). The `reverb` and `delay` options each take
four send levels between 0 and 128. Neutral defaults are unity faders and
zero sends.

`echo1` through `echo4` each take a sixteen-cell pass/rest pattern, one cell
per sixteenth note. During playback the current cell gates that track's delay
send. While stopped, every track passes. `echo=off` closes the whole delay
send in either state. Closing a send leaves the recorded echoes ringing.

| Mixer CC | Effect |
| --- | --- |
| 16–19 | Track A–D faders (0–255). |
| 20–23 | Track A–D reverb sends (0–128). |
| 24–27 | Track A–D delay sends (0–128). |
| 64 | Open or close the Beat Echo input. |

## Returns and stereo master

Both `reverb` and `delay` have one `in` and one wet-only `out`. Both accept
`wet` (0–128) and `enabled=on|off`. Reverb takes `decay` (0–127). Delay
takes `feedback` (0–95 percent) and either `beats` or `time-ms` (1–2000).
The default settings from the FM-1 are reverb wet 104, decay 90, delay wet 76,
feedback 43 and dotted-eighth echo spacing. Each delay reserves enough PCM
history at startup for live changes up to four beats at 30 BPM.
Fixed millisecond delays retain their spacing across tempo changes.

The `master` inputs are `dry`, `reverb` and `delay`. Its `left` and `right`
outputs share a three-band EQ, stereo-linked compressor, makeup gain and
peak limiter. Both returns default to center. Use `reverb-pan` and
`delay-pan` between −64 (left) and 64 (right) to position the wet returns.
EQ controls `low`, `mid`, `high` use whole dB from −12 to +12. Compressor
controls are `dynamics=on|off`, `threshold` (−36 to 0 dBFS), `ratio-x2`
(2–16), `makeup` (0–12 dB) and `ceiling` (−12 to 0 dBFS). A bare `master`
starts with flat EQ, a −12 dBFS threshold, 2:1 ratio, +2 dB makeup and a
−1 dBFS sample-peak ceiling. The 3389 rack sets the threshold to −10 dBFS,
makeup to +1 dB and ceiling to −3 dBFS.
Set `eq=off` to bypass the EQ. The final stereo fader `volume` ranges
from 0 to 128 and defaults to unity (128). Its gain slews over at most
128 samples to avoid a discontinuity on a live edit.

An in-process editor can call `Editor::edit_effect(alias, rack::Edit)`
to change an insert, its detector source, Beat FX controls and rhythms,
sends, returns or master settings. The host applies edits in queue order
at the next block boundary. Parameter edits preserve the running effect's
history. Choosing a different insert type starts that processor with fresh
history. The editor's playback snapshot reports the first master's gain
reduction for the same block as the stereo output meters.

`headroom` on the mixer/master pair is a matching right/left shift of the dry
signal only. Set both to 3 to reserve the FM-1's three bits of dry summing
headroom between the nodes, or leave both at their default of zero. A new
processor inserted between these two dry ports receives the attenuated signal.

| Node | CC | Effect |
| --- | --- | --- |
| Reverb | 91, 70, 64 | Wet, decay, enable. |
| Delay | 91, 70, 64 | Wet, feedback (0–95%), enable. |
| Master | 20–22, 23, 64 | Low/mid/high EQ, makeup, dynamics enable. |
