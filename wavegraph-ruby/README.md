# wavegraph.rb

[![RubyGems](https://img.shields.io/gem/v/wavegraph?logo=ruby)][gem]
[![Build status](https://github.com/wavegraph-audio/wavegraph/actions/workflows/wavegraph-ruby.yml/badge.svg?branch=main&event=push)][ci]
[![Project Chat](https://img.shields.io/badge/discord-join_chat-blue.svg)][chat-link]

Embed the [WaveGraph audio engine][wavegraph] in a Ruby application. The
`wavegraph` gem runs the synths, drum machines and effects in your process.
Ruby supplies the patch and sends MIDI controls while the engine sequences
notes on the audio sample clock.

## Install

Use Ruby 3.1 or later. Each platform gem includes the native engine.
Check the [published versions][versions] for your platform.

| Gem platform | Runtime |
| --- | --- |
| `arm64-darwin` | Apple silicon, macOS 14.2+ (CoreAudio) |
| `x86_64-linux-gnu`, `aarch64-linux-gnu` | glibc Linux (Ubuntu 22.04 baseline), `libasound.so.2` (ALSA), RubyGems 3.3.22+ |

In an application with a Gemfile, add the gem with Bundler.

```sh
bundle add wavegraph
```

For a standalone Ruby script, install it directly.

```sh
gem install wavegraph
```

On an Intel Mac or on musl Linux (x86-64 or AArch64), [build from the checkout][build].

## Play the factory rack

`WaveGraph.open` starts the 3389 rack with two TB-303 bass lines, a TR-808
and a TR-909. This plays one bar, pauses the sequencer to play a note on the
first 303, then restarts the patterns at step one.

```ruby
require "wavegraph"

WaveGraph.open(bpm: 120) do |rack|
  sleep 2
  rack.stop
  rack.note_on(38, velocity: 116, channel: 1)
  sleep 0.25
  rack.note_off(38, channel: 1)
  rack.play
  sleep 2
end
```

The block returns its last value and shuts down the engine on exit, including
when the block raises. MIDI channels run from 1 to 16 and default to 1.

## Play a bass line

Pass a WaveGraph Language (`.wg`) patch to build your own rack. Here a
square-wave 303 loops an eight-step pattern while Ruby moves its cutoff
once per beat.

```ruby
require "wavegraph"

acid = <<~WG
  node bass tb303 ch=1 wave=square resonance=0.82 steps=38!,-,38,45,38,-,50!,38
  gain trim bass.out 80
  output left trim.out
  output right trim.out
WG

bpm = 124
WaveGraph.open(acid, bpm:) do |host|
  [32, 48, 64, 80, 96, 80, 64, 48].each do |cutoff|
    host.cc(74, cutoff)
    sleep 60.0 / bpm
  end
end
```

The [patch reference][patches] lists instruments, effects and their MIDI
controls. The [acid example][acid] shipped with the gem adds a four-on-the-floor
909 kick and uses it to sidechain the bass. Run it from your bundled application.

```sh
bundle exec ruby "$(bundle info wavegraph --path)/examples/acid.rb"
```

## Load a patch from disk

Pass `File.binread("bass.wg")` to `WaveGraph.open` to play a patch file.
To reuse it, compile it once and pass the result to each host. Each host
takes its own copy. Set `headless: true` to run at playback speed without
opening an audio device.

```ruby
require "wavegraph"

patch = WaveGraph.compile(File.binread("bass.wg"))
begin
  [110, 124].each do |tempo|
    WaveGraph.open(patch, bpm: tempo, headless: true) do |host|
      host.cc(74, 90)
    end
  end
ensure
  patch.close
end
```

Compilation errors raise `WaveGraph::InvalidPatch` with the native
diagnostic. The compiler checks the patch language at compile time.
The host checks instrument-specific options when it starts.

## Control a running host

For an interactive session, use `host = WaveGraph::Host.start` and call
`host.shutdown` when finished. The default wait is five seconds.
`shutdown(timeout_ms: 0)` requests shutdown and polls. If it returns
`false`, the handle is still live and a later call can finish the join.
Local shutdown also works after the peer socket closes.

`host.socket` is the connected Ruby `UNIXSocket` for applications that
speak the [WaveGraph Remote wire protocol][remote]. Coordinate reads and
writes when combining raw socket traffic with the MIDI helpers.

## Install from the checkout

Build on macOS 14.2+ or 64-bit Linux with Ruby 3.1+, Bundler and Rust 1.95+.
On Debian or Ubuntu, install `pkg-config` and `libasound2-dev` for the
ALSA backend. macOS uses CoreAudio.

```sh
cd wavegraph-ruby
bundle install
bundle exec rake build
gem install ./pkg/wavegraph-*.gem
ruby examples/acid.rb
```

`rake build` packages the native library for the build machine. To cross-compile,
set `CARGO_BUILD_TARGET` to the Rust target triple and configure its linker in
Cargo. For Linux, point `pkg-config` at the target's ALSA development files.
The build environment determines the libc and minimum symbol versions.

## Develop against a local host build

`WAVEGRAPH_LIBRARY` selects a shared library by path and takes
precedence over the copy in a platform gem. From a Linux workspace
checkout, run the tests against a debug build.

```sh
cargo rustc -p wavegraph --locked --lib --no-default-features --features ffi --crate-type cdylib
export WAVEGRAPH_LIBRARY="$PWD/target/debug/libwavegraph.so"
cd wavegraph-ruby
bundle install
bundle exec rake test
```

Use `libwavegraph.dylib` on macOS. To build a generic Ruby gem for an
application that supplies its own native library, run
`gem build wavegraph.gemspec` from this directory.

## Publish to RubyGems

After merging a gem version bump, push a new `wavegraph-ruby/v<VERSION>` tag.
The [release workflow][publish] builds each platform gem on its native runner,
installs it and runs the headless tests against the installed copy. Once all
platforms pass, it publishes each tested gem through the `rubygems` environment.
RubyGems 4.1 attempts a Sigstore attestation at push time. Choose **Run workflow**
on `main` for a dry run that leaves one downloadable artifact per platform.

The release task verifies the crates.io archive for `wavegraph` 0.1.3 against
its SHA-256 checksum, uses the archive's `Cargo.lock`, and packages the native
dependency notices. To reproduce the build, run `bundle exec rake build:release`
in `wavegraph-ruby/` on Ubuntu 22.04 or set `MACOSX_DEPLOYMENT_TARGET=14.2`
when running it on macOS. The gem is written to `pkg/release/`.

## License

The Ruby binding is licensed under either of

- [Apache License, Version 2.0][apache]
- [MIT License][mit]

at your option. Platform gems include notices for the bundled native code
in `licenses/`.

### Contribution

Unless you explicitly state otherwise, you license any contribution you
intentionally submit for inclusion in this work (as defined in the Apache-2.0
license) under both licenses above, without additional terms or conditions.

[gem]: https://rubygems.org/gems/wavegraph
[ci]: https://github.com/wavegraph-audio/wavegraph/actions/workflows/wavegraph-ruby.yml
[chat-link]: https://discord.gg/bq8NYQWzm5
[wavegraph]: https://wavegraph.org/
[versions]: https://rubygems.org/gems/wavegraph/versions
[build]: https://github.com/wavegraph-audio/wavegraph/blob/main/wavegraph-ruby/README.md#install-from-the-checkout
[patches]: https://docs.rs/wavegraph/0.1.3/wavegraph/#write-a-patch
[acid]: https://github.com/wavegraph-audio/wavegraph/blob/main/wavegraph-ruby/examples/acid.rb
[remote]: https://github.com/wavegraph-audio/wavegraph/blob/main/wavegraph-remote/README.md#protocol-and-scope
[publish]: https://github.com/wavegraph-audio/wavegraph/actions/workflows/publish-rubygem.yml
[apache]: https://github.com/wavegraph-audio/wavegraph/blob/main/wavegraph-ruby/LICENSE-APACHE
[mit]: https://github.com/wavegraph-audio/wavegraph/blob/main/wavegraph-ruby/LICENSE-MIT
