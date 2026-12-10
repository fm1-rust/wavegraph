//! Waveform-similarity overlap-add for tempo changes around normal playback speed.

use core::ops::Range;

// At 44.1 kHz each hop plays 17.4 ms at the original pitch. The 5.8 ms
// overlap and ±11.6 ms search cover more than a full cycle of a 45 Hz bass.
const HOP: usize = 768;
const OVERLAP: usize = 256;
const SEARCH: usize = 512;

/// A fixed-storage stereo time-stretcher for a 44.1 kHz PCM16LE source.
/// Both channels use the same splice. The caller owns the tempo and source
/// clock, so waveform display and beat effects can use that clock directly.
///
/// Call [`Self::render`] until the output block is full or it returns empty.
/// For a microSD decoder, retain the requested neighborhood in a PCM buffer.
/// Playback can then borrow it without performing storage I/O in the callback.
#[derive(Clone, Debug)]
pub struct StereoStretcher {
    grain: [[i16; 2]; HOP + OVERLAP],
    ready: usize,
    next_source: Option<usize>,
}

impl Default for StereoStretcher {
    fn default() -> Self {
        Self::new()
    }
}

#[allow(
    clippy::arithmetic_side_effects,
    reason = "Grain indices are bounded by INPUT_FRAMES. Absolute track offsets saturate."
)]
impl StereoStretcher {
    /// Maximum number of consecutive stereo source frames requested per hop.
    pub const INPUT_FRAMES: usize = HOP + OVERLAP + 2 * SEARCH;

    /// Start with no buffered audio. Suitable for static storage.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            grain: [[0; 2]; HOP + OVERLAP],
            ready: 0,
            next_source: None,
        }
    }

    /// Discard the previous track or cue point without clearing sample memory.
    pub fn reset(&mut self) {
        self.ready = 0;
        self.next_source = None;
    }

    /// Unplayed audio at the old splice, including its overlap, for a host
    /// crossfading back to direct playback. Empty after a reset.
    #[must_use]
    pub fn continuation(&self) -> &[[i16; 2]] {
        if self.next_source.is_some() {
            &self.grain[HOP - self.ready..]
        } else {
            &[]
        }
    }

    /// Return up to `limit` output frames starting at the current source-clock
    /// `position`. Advance that clock by the tempo ratio times the **returned**
    /// length. Pass the remaining output-frame count at the current tempo
    /// once EOF is known. This anchors the last splice to the recording's end.
    ///
    /// The reader sees at most one bounded range. Return an empty slice if
    /// the window is still loading. While `remaining` is `None`, a partial
    /// read also holds position for retry. Once the decoder has finished,
    /// a short final window is valid. Between splices no read is needed.
    /// Reset before seeking or changing the source.
    pub fn render<'pcm>(
        &mut self,
        position: usize,
        limit: usize,
        remaining: Option<usize>,
        read: impl FnOnce(Range<usize>) -> &'pcm [[u8; 4]],
    ) -> &[[i16; 2]] {
        let count = limit.min(remaining.unwrap_or(usize::MAX));
        if count == 0 {
            return &[];
        }
        if self.ready == 0 {
            // The first grain starts exactly at the cue. Later grains search
            // around the transport, never around the previously chosen splice.
            let radius = if self.next_source.is_some() {
                SEARCH
            } else {
                0
            };
            // Keep a nearby natural continuation readable even when a bass
            // period puts it just outside the search. An attack can delay a
            // correction by up to one overlap; the input window stays fixed.
            let center = self
                .next_source
                .filter(|&next| next.abs_diff(position) <= SEARCH + OVERLAP)
                .map_or(position, |next| {
                    position.clamp(next.saturating_sub(radius), next.saturating_add(radius))
                });
            let start = center.saturating_sub(radius);
            let end = center.saturating_add(radius + HOP + OVERLAP);
            let pcm = read(start..end);
            if pcm.is_empty() || (pcm.len() < end - start && remaining.is_none()) {
                return &[];
            }
            let nominal = (position - start).min(pcm.len() - 1);
            let offset = match (self.next_source, remaining) {
                (None, _) => nominal,
                (Some(_), Some(n)) if n <= HOP => pcm.len().saturating_sub(n),
                (Some(next), _) => {
                    match_overlap(&self.grain[HOP..], pcm, nominal, next.checked_sub(start))
                }
            };
            let (body, tail) = self.grain.split_at_mut(HOP);
            let input = &pcm[offset..];
            let body_len = input.len().min(HOP);
            decode_into(&input[..body_len], body);
            if self.next_source.is_some() {
                let fade = remaining.unwrap_or(OVERLAP).min(OVERLAP);
                crossfade(&tail[..fade], body);
            }
            decode_into(&input[body_len..], tail);
            self.next_source = Some(start.saturating_add(offset + HOP));
            self.ready = HOP;
        }
        let start = HOP - self.ready;
        let take = count.min(self.ready);
        self.ready -= take;
        &self.grain[start..start + take]
    }
}

fn frame([l0, l1, r0, r1]: [u8; 4]) -> [i16; 2] {
    [i16::from_le_bytes([l0, l1]), i16::from_le_bytes([r0, r1])]
}

fn decode_into(input: &[[u8; 4]], output: &mut [[i16; 2]]) {
    let count = input.len().min(output.len());
    for (dst, &src) in output.iter_mut().zip(input) {
        *dst = frame(src);
    }
    output[count..].fill([0; 2]);
}

#[allow(
    clippy::arithmetic_side_effects,
    reason = "The overlap is 1..=256 frames. A weighted PCM16 difference fits i32."
)]
fn crossfade(tail: &[[i16; 2]], body: &mut [[i16; 2]]) {
    let length = i32::try_from(tail.len()).expect("overlap length");
    for (i, (new, old)) in (1..=length).zip(body.iter_mut().zip(tail)) {
        let weight = if tail.len() == OVERLAP {
            i
        } else {
            (i << 8) / length
        };
        for (new, &old) in new.iter_mut().zip(old) {
            let delta = i32::from(*new) - i32::from(old);
            let sample = i32::from(old) + ((delta * weight) >> 8);
            *new = i16::try_from(sample).expect("convex mix of PCM16");
        }
    }
}

// Compare both channels independently so a panned or antiphase signal still
// drives alignment. Search at eight-frame intervals, then refine to one frame.
#[allow(
    clippy::arithmetic_side_effects,
    reason = "At most 32 PCM16 difference pairs fit in a u32. Offsets are bounded by the window."
)]
fn match_overlap(
    tail: &[[i16; 2]],
    pcm: &[[u8; 4]],
    nominal: usize,
    natural: Option<usize>,
) -> usize {
    let last = pcm.len().saturating_sub(HOP).min(nominal + SEARCH);
    let first = nominal.saturating_sub(SEARCH).min(last);
    let center = nominal.min(last);
    // A near-identical period can recur many times within the search. Price
    // 32 frames of displacement at one sample of waveform slope, so ties in
    // pitched material stay close to the beat grid. Include both channels.
    let slope: u32 = tail
        .windows(2)
        .step_by(8)
        .map(|w| u32::from(w[0][0].abs_diff(w[1][0])) + u32::from(w[0][1].abs_diff(w[1][1])))
        .sum();
    let score = |offset: usize| {
        let error: u32 = tail
            .iter()
            .zip(&pcm[offset..])
            .step_by(8)
            .map(|(old, &new)| {
                let [l, r] = frame(new);
                u32::from(l.abs_diff(old[0])) + u32::from(r.abs_diff(old[1]))
            })
            .sum();
        let distance = u32::try_from(offset.abs_diff(nominal)).expect("bounded window");
        (error + (slope / 32) * distance, distance)
    };
    let natural = natural.filter(|&at| at <= pcm.len().saturating_sub(HOP));
    let coarse = (first..=last)
        .step_by(8)
        .chain([center])
        .chain(natural.filter(|&at| (first..=last).contains(&at)))
        .min_by_key(|&at| score(at))
        .unwrap_or(center);
    let splice = (coarse.saturating_sub(7).max(first)..=(coarse + 7).min(last))
        .min_by_key(|&at| score(at))
        .unwrap_or(coarse);
    // Skipping or repeating a sharp attack can remove a drum hit or play it
    // twice. Continue straight through it when that continuation is still
    // inside the input window. The next hop targets the same transport clock.
    if let Some(at) = natural.filter(|&at| at != splice) {
        let region = at.min(splice).saturating_sub(1)..(at.max(splice) + OVERLAP).min(pcm.len());
        if has_attack(&pcm[region]) {
            return at;
        }
    }
    splice
}

#[allow(
    clippy::arithmetic_side_effects,
    reason = "At most INPUT_FRAMES PCM16 differences and their crest factor fit in u32."
)]
fn has_attack(pcm: &[[u8; 4]]) -> bool {
    let mut total = 0_u32;
    let mut peak = 0;
    for pair in pcm.windows(2) {
        let [l, r] = frame(pair[0]);
        let [next_l, next_r] = frame(pair[1]);
        let change = u32::from(l.abs_diff(next_l).max(r.abs_diff(next_r)));
        peak = peak.max(change);
        total += change;
    }
    peak > 128 && peak * u32::try_from(pcm.len()).expect("bounded window") > 8 * total
}
