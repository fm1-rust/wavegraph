# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## 0.1.3

- Add sequence-bank transfer messages for exchanging FM-1 patterns and
  scenes over MIDI.

## 0.1.2 (2026-12-05)

### Added

- `Client::request_shutdown` asks a desktop host to shut down over an existing
  connection. The `protocol::shutdown` and `protocol::is_shutdown` helpers
  encode and recognize the request. MIDI Stop still pauses playback.

## 0.1.1 (2026-12-04)

### Added

- Add cursor editing and per-session command history to the `wr` REPL.
- Add `UnixTransport` and `socket_path` for `std` clients on Unix.
- Add `MidiCommand::decode` for MIDI notes, control changes, Start and Stop.

### Changed

- The default build now includes `wr`. On Unix it connects to the local DSP
  host by default. Use `--socket PATH` to select another socket. Enable the
  `fm1` Cargo feature and pass `--fm1` to control an FM-1 over USB MIDI.
- Library users who need `UsbTransport` must now enable `usb` or `fm1`.

## 0.1.0 (2026-12-01)
Initial release
