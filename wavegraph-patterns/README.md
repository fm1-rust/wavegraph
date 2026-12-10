# wavegraph-patterns

Factory MIDI clips for WaveGraph's sequencers. The build compiles each selected
bank's sixteen Standard MIDI Files to 32 ticks per quarter note. A `Clip` borrows
its pitches and ordered note and controller events from the image without
allocating. [API documentation](https://docs.rs/wavegraph-patterns)

| Cargo feature | Factory material |
| --- | --- |
| `tb303-low`, `tb303-high` | Lower and upper 303 lines, independently selectable |
| `tr808`, `tr909` | Individual drum kits |
| `mono`, `organ`, `supersaw`, `wavetable` | Individual melodic banks |
| `sampler`, `house-m7` | Sampler phrases and House m7 chord stabs |
| `wg338` | Both 303 lines and both drum kits |
| `fm1-sync` | FM-1 factory fingerprints, saved step addresses, and scene and take encoding for USB transfers |
| `fm1` | All ten banks, the WGS1 flash image and its sync metadata |

The default build selects zero banks. For example, enable `tr808` to read
`Bank::Tr808.clip(0)`. Slot indices start at zero. To edit a factory clip,
replace its `.mid` in the shared source directory and rebuild the application.
[Factory MIDI and arrangement credits](midi/README.md)
