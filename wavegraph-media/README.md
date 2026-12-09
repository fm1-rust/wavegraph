# wavegraph-media

Progressive audio loading and clip analysis for WaveGraph. Analysis runs
independently of playback, and the host owns component storage and scheduling.

The default build is `no_std` and does not allocate. `PeakAccumulator` consumes
PCM a frame at a time and can emit peaks into caller-owned storage. The `alloc`
feature provides a multiresolution peak pyramid. `std` adds shared progressive
PCM pages and concurrent waveform publication. `mp3` adds Symphonia decoding
and track metadata.

See the [crate documentation](https://docs.rs/wavegraph-media/).
