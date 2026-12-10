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

## Tempo analysis

`tempo::TempoDetector` estimates the predominant pulse between 60 and 200 BPM.
Supply the sample rate of the decoded stereo PCM16LE stream. The first estimate
can appear after six seconds of audio. It updates during analysis and at EOF.
An estimate belongs to the recording and can be shared by decks playing it at
different positions. A break with strong alternating accents can still suggest
half or double its intended tempo.

`first_transient_frame()` supplies a stable cue point on the same PCM frame
clock. It looks for a short rise above the background in either channel and
uses eight milliseconds of lookahead to locate the leading edge of that attack.
Quiet noise and codec pre-echo below the attack threshold are skipped. The
cue can arrive before the first BPM estimate. A recording with a pickup
can place this cue before the first musical downbeat.

## Key analysis

`key::KeyDetector` estimates one predominant major or minor key for the
recording. It accepts the same 8–192 kHz stereo PCM16LE stream as the tempo
detector. The first estimate needs eight tonal windows, about 1.7 seconds
of pitched audio at 44.1 kHz. Estimates update as more music arrives.
`finish()` scores the full recording. Weak or ambiguous evidence can return
`None`, including at EOF.

The detector takes local spectral peaks from both channels, folds them across
octaves, and estimates tuning in thirds of a semitone. It gives the bass a
separate vote for the tonic and uses quieter chord tones to distinguish major
and minor. Each instance has fixed inline storage and a const constructor
for caller-owned storage on embedded targets. A completed window runs a
512-point transform during that cursor step.

`Key::tonic()` and `Key::mode()` retain the musical result. `Key::camelot()`
returns a static label such as `8A` for A minor or `8B` for C major.
The desktop decoder can analyze local MP3s from the command line.

```sh
cargo run --release -p wavegraph-media --features mp3 --example detect_key -- track.mp3
```

## Feeding an analyzer

`cursor::AnalysisCursor::step` feeds either detector from three sources.

| PCM source | Storage | Read behavior |
| --- | --- | --- |
| `Clip::cursor()` (`std`) | Immutable, shared decoder pages | Borrows a page in place and yields if the decoder has yet to publish the next one. |
| `Vec<Frame>` (`alloc`) | A fully decoded track | Moves the buffer into the cursor and borrows a slice on each step. |
| `DecoderBlocks` (core only) | One caller-owned output block | Refills from a sequential decoder after the previous block has been consumed. |

For an FM-2 idle task, keep the detector, cursor, and analysis decoder alive
between wakes. Give that decoder its own file position on microSD. It can open
the track a second time and decode sequentially while playback owns its own
decoder. The task can consume, for example, 128 PCM frames per wake even if
one codec packet produces 1,152 frames. The cursor retains the unread tail.
Use `Pending` to yield while an SD request is outstanding or playback needs the
bus. The frame budget bounds detector input. The driver and codec must also
bound their own work per refill.
