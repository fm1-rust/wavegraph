# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## Unreleased

- Mark `Message` as `#[non_exhaustive]`. Downstream matches need a wildcard arm.
- Add filter envelope messages for ADSR, source and depth.
- Add oscillator shape control for sine, triangle, sawtooth and square.
- Add `Monosynth::render_if_active` for mixers that skip suspended voices.

## 0.1.0 (2026-12-01)
Initial release
