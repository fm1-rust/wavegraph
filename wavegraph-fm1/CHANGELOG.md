# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## 0.1.2 (2026-12-02)

### Fixed

- Verify release attestations using the annotated `fm1-build` v1 tag's
  object ID so the emulator deployment can proceed after verification.

## 0.1.1 (2026-12-01)

### Added

- Bundle the Firmware Hub updater in the `.fwsc` package. USB-enabled FM-1
  units can start an update directly from running WaveGraph firmware.
- Publish build attestations for the `.fwsc` package and the emulator
  `.bin`. Verify both against the release tag, source commit and builder
  before deploying the emulator image.

### Changed

- Update to `wavegraph-303` 0.1.2. The TB-303 shares its Q23 render loop
  to save 1,460 bytes of executable SRAM and skips redundant work in the
  filter and overdrive paths.
- Raise the minimum supported Rust version for `wavegraph-fm1` to 1.95.

## 0.1.0 (2026-12-01)
Initial release
