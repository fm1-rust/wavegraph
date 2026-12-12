# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## Unreleased

- Add the `build` feature for compiling WGL in Cargo build scripts. Combine
  signal source files, inspect native nodes and output buses, and write the
  compiled bytecode under `OUT_DIR`.
- Generate a kit's MIDI receive and transmit methods from its WGL note patch.

## 0.1.1 (2026-12-08)

- Expand named WGL subpatches with scoped instances and public inlets and outlets.
- Compile MIDI note filters and their connections with `compile_note_patch`.

## 0.1.0 (2026-12-04)
Initial release
