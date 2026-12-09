# wavegraph-media

Progressive audio loading and clip analysis for WaveGraph. Analysis runs
independently of playback, and the host owns component storage and scheduling.

The default build is `no_std` and does not allocate. `PeakAccumulator` consumes
PCM a frame at a time and can emit peaks into caller-owned storage. The `alloc`
feature provides a multiresolution peak pyramid. `std` adds shared progressive
PCM pages and concurrent waveform publication. `mp3` adds Symphonia decoding
and track metadata.

`Load::open_with_events` delivers one `LoadEvent::Metadata` before the first
PCM page of every successfully opened file. Its `TrackMetadata` contains the
display title, artist, album and optional embedded cover. `title_from_filename`
is true whenever the loader supplies the filename stem, even if other tags
are present. Hosts can forward the message and decode the image independently
of playback. Enable the host crate's `media` feature to use the same API
through `wavegraph::media`.

See the [crate documentation](https://docs.rs/wavegraph-media/).
