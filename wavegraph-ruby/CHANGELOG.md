# Changelog

## 0.1.2 (2026-12-05)

- Ship native gems for `x86_64-linux-gnu` and `aarch64-linux-gnu`. The
  Ubuntu 22.04 builds bundle the WaveGraph 0.1.3 host and use the system
  ALSA library (`libasound.so.2`) for playback.
- Honor `CARGO_BUILD_TARGET` when building a platform gem from source.

## 0.1.1 (2026-12-05)

- Introduce wavegraph.rb with examples for embedding the factory rack and
  playing a custom patch. Include the guide in the gem's RDoc.
- Expand the RubyGems description and link to the bass-line example and issue
  tracker.
- Use RubyGems 4.1 in the release workflow for automatic Sigstore signing.

## 0.1.0 (2026-12-05)

- Embed the WaveGraph 0.1.3 host in Ruby. Start the factory 3389 rack or
  supply a `.wg` patch to `WaveGraph.open`. Use `WaveGraph.compile` to reuse a
  patch across hosts.
- Send MIDI notes, control changes and transport commands, or use the host's
  Unix socket for graph discovery. Headless playback runs at the DSP rate.
- The macOS platform gem includes the native host library and its license
  notices.
