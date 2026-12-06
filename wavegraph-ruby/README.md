# wavegraph

Play a TB-303 bass line, add a 909, and change the sound from Ruby. The
`wavegraph` gem embeds the WaveGraph audio engine through Ruby FFI. Ruby
supplies the patch and performance controls. The DSP worker sequences the
notes and the host's Tokio runtime handles audio and control I/O.

## Install

With Ruby 3.1 or later, install the native gem for your Mac from RubyGems.

```sh
gem install wavegraph
```

The macOS gem bundles the WaveGraph host and uses CoreAudio on macOS 14.2
or later. RubyGems installs the `ffi` dependency. Check the
[published platforms](https://rubygems.org/gems/wavegraph/versions) for your
Ruby architecture, or [build from the checkout](#install-from-the-checkout).

## Play a bass line

```ruby
require "wavegraph"

acid = <<~WG
  node bass tb303 ch=1 wave=square resonance=0.82 steps=38!,-,38,45,38,-,50!,38
  gain trim bass.out 80
  output left trim.out
  output right trim.out
WG

WaveGraph.open(acid, bpm: 124) do |host|
  [32, 48, 64, 80, 96, 80, 64, 48].each do |cutoff|
    host.cc(74, cutoff)
    sleep 60.0 / 124
  end
end
```

The bass line loops in sixteenth notes on the DSP sample clock. Ruby
moves its cutoff once per beat. The [acid example](examples/acid.rb)
adds a 909 drum pattern and mixes both instruments into a stereo patch.

## Install from the checkout

Build on macOS 14.2+ or 64-bit Linux with Ruby 3.1+, Rake and Rust 1.95+.
On Debian or Ubuntu, install `pkg-config` and `libasound2-dev` to build
the audio backend. macOS uses CoreAudio.

```sh
cd wavegraph-ruby
rake build
gem install ./pkg/wavegraph-*.gem
ruby examples/acid.rb
```

`rake build` packages the native library for the build machine. On Linux,
the native build determines the libc and minimum symbol versions
required by the binary. Build release gems on the oldest OS version
you intend to support for each platform.

## Use an existing patch or rack

`WaveGraph.open(File.binread("bass.wg")) { |host| ... }` starts a
patch from disk. Omit the source to start the factory 3389 rack with
two 303s, an 808 and a 909. The block returns its last value and
shuts down the engine on exit, including when the block raises.

```ruby
WaveGraph.open(bpm: 120) do |rack|
  rack.stop                          # Pause the factory sequences
  rack.note_on(38, velocity: 116, channel: 1)
  sleep 0.25
  rack.note_off(38, channel: 1)
  rack.play                          # Restart the sequences at step one
  sleep 2
end
```

Channels are numbered 1 through 16 and default to 1. `host.socket` is
the connected Ruby `UNIXSocket` for applications that speak the
[WaveGraph Remote wire protocol][remote]. Coordinate reads and writes
when combining raw socket traffic with the MIDI helpers.

For interactive sessions use `host = WaveGraph::Host.start(...)` and
call `host.shutdown` when finished. The default wait is five seconds.
`shutdown(timeout_ms: 0)` requests shutdown and polls. A `false`
return means the handle is still live and a later call can finish the
join. Local shutdown also works if the peer socket has already closed.

To use a patch in several hosts, compile it once. Each running host
takes its own copy. `headless: true` runs the DSP at playback speed
without opening an audio device.

```ruby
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

## Develop against a local host build

`WAVEGRAPH_LIBRARY` selects a shared library by path and takes
precedence over the copy in a platform gem. From a Linux workspace
checkout, run the tests against a debug build.

```sh
cargo rustc -p wavegraph --locked --lib --no-default-features --features ffi --crate-type cdylib
export WAVEGRAPH_LIBRARY="$PWD/target/debug/libwavegraph.so"
cd wavegraph-ruby
gem install ffi minitest rake
rake test
```

Use `libwavegraph.dylib` on macOS. To build a generic Ruby gem for an
application that supplies its own native library, run
`gem build wavegraph.gemspec` from this directory.

## Publish to RubyGems

After merging a Ruby version bump, push a new `wavegraph-ruby/v<VERSION>` tag.
The **Publish to RubyGems** workflow builds the Apple silicon gem with
`rake build:release`, installs it, runs the headless tests, and publishes the
tested file. Choose **Run workflow** on `main` for a dry run that leaves the
gem available as a workflow artifact.

The gem's trusted publisher uses the `fm1-rust/wavegraph` repository,
the workflow filename `publish-rubygem.yml`, and the `rubygems` environment.

The release task verifies the crates.io archive for `wavegraph` 0.1.3 against
its SHA-256 checksum, uses the archive's `Cargo.lock`, and packages the native
dependency notices. To reproduce the build on a Mac, run
`MACOSX_DEPLOYMENT_TARGET=14.2 rake build:release` in `wavegraph-ruby/`.
The gem is written to `pkg/release/`.

[remote]: https://github.com/fm1-rust/wavegraph/blob/main/wavegraph-remote/README.md#protocol-and-scope
