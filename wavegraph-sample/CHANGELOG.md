# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## 0.1.2

### Added
- Add `pcm16_from_f32` for floats in signed 16-bit PCM units. It truncates
  toward zero, clips at the PCM rails, and maps NaN to silence.

## 0.1.1 (2026-12-01)
### Added
- `I24::from_pcm_f32` to convert floats in 24-bit PCM units. It truncates
  toward zero, clips out-of-range values, and maps NaN to silence.

### Changed
- Give `I24` the layout of `i32` and expose its native PCM words through `I24::as_i32_slice`.

## 0.1.0 (2026-11-20)
Initial release
