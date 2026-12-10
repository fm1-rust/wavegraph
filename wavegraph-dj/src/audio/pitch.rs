//! Deck tempo, with one source-frame clock for varispeed and key lock.

use super::{
    Deck, Extent, FRAME_BYTES, FRAMES, I24, Message, PcmScratch, Process, ProcessContext,
    StereoSampler,
};

pub(crate) const SUBFRAMES: usize = 10_000;

/// Signed hundredths of one percent on an eight-percent pitch fader.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Pitch(i16);

#[allow(
    clippy::arithmetic_side_effects,
    reason = "The fader is bounded to ±800 basis points."
)]
impl Pitch {
    pub(crate) const LIMIT: i16 = 800;
    pub(crate) fn new(basis_points: i16) -> Self {
        Self(basis_points.clamp(-Self::LIMIT, Self::LIMIT))
    }

    pub(crate) const fn basis_points(self) -> i16 {
        self.0
    }

    const fn step(self) -> usize {
        SUBFRAMES.saturating_add_signed(self.0 as isize)
    }

    pub(super) const WINDOW: usize = (FRAMES * Self(Self::LIMIT).step()).div_ceil(SUBFRAMES) + 1;
    pub(crate) fn source_frames(self, output: usize) -> usize {
        (output / SUBFRAMES)
            .saturating_mul(self.step())
            .saturating_add((output % SUBFRAMES * self.step()) / SUBFRAMES)
    }

    pub(crate) fn output_frames(self, source: usize) -> usize {
        let step = self.step();
        (source / step)
            .saturating_mul(SUBFRAMES)
            .saturating_add((source % step * SUBFRAMES + step / 2) / step)
    }
    /// First output frame at or beyond an upcoming source-frame boundary.
    pub(crate) fn crossing(self, distance: usize, fraction: usize) -> usize {
        distance
            .saturating_mul(SUBFRAMES)
            .saturating_sub(fraction)
            .div_ceil(self.step())
    }

    pub(crate) fn bpm_tenths(self, original: u16) -> u32 {
        (u32::from(original) * u32::try_from(self.step()).expect("bounded rate") + 5000) / 10_000
    }
}

impl Deck {
    #[allow(
        clippy::arithmetic_side_effects,
        reason = "A Q23 difference times at most 64 fits i32, and the fade length is positive."
    )]
    pub(super) fn render_pcm(
        &mut self,
        extent: Extent,
        scratch: &mut PcmScratch,
        cx: &mut ProcessContext<'_, '_, Message, I24>,
    ) -> usize {
        if self.key_lock && self.pitch != Pitch::default() {
            return self.render_stretched(extent, scratch, cx);
        }
        let count = self.render_varispeed(extent, scratch, cx);
        // On unlock or return to center the old splice can be several ms
        // from the nominal playhead. Crossfade its continuation into dry PCM.
        if count != 0 && !self.stretcher.continuation().is_empty() {
            let [left, right] = &mut *cx.outputs else {
                unreachable!("stereo deck outlets")
            };
            let fade = count.min(64);
            let length = i32::try_from(fade).expect("short crossfade");
            for (i, old) in self.stretcher.continuation().iter().take(fade).enumerate() {
                let wet = i32::try_from(fade - i).expect("short crossfade");
                let mix = |dry: I24, old: i16| {
                    let delta = (i32::from(old) << 8) - dry.inner();
                    I24::new_unchecked(dry.inner() + delta * wet / length)
                };
                left[i] = mix(left[i], old[0]);
                right[i] = mix(right[i], old[1]);
            }
            self.stretcher.reset();
        }
        count
    }

    #[allow(
        clippy::arithmetic_side_effects,
        reason = "Block-local phase and PCM lookahead are fixed and bounded."
    )]
    fn render_stretched(
        &mut self,
        extent: Extent,
        scratch: &mut PcmScratch,
        cx: &mut ProcessContext<'_, '_, Message, I24>,
    ) -> usize {
        let [left, right] = &mut *cx.outputs else {
            unreachable!("stereo deck outlets")
        };
        let mut rendered = 0;
        while self.playing && rendered < cx.frames && self.frame < extent.frames {
            let available = self
                .pitch
                .crossing(extent.frames - self.frame, self.fraction);
            let limit = (cx.frames - rendered).min(available);
            let source = &self.pcm;
            let hop = self.stretcher.render(
                self.frame,
                limit,
                extent.complete.then_some(available),
                |range| {
                    let count = range.len().min(extent.frames.saturating_sub(range.start));
                    source
                        .read_frames(range.start, &mut scratch[..count * FRAME_BYTES])
                        .as_chunks::<FRAME_BYTES>()
                        .0
                },
            );
            if hop.is_empty() {
                break;
            }
            for &[l, r] in hop {
                left[rendered] = I24::new_unchecked(i32::from(l) << 8);
                right[rendered] = I24::new_unchecked(i32::from(r) << 8);
                rendered += 1;
            }
            let phase = self.fraction + self.pitch.step() * hop.len();
            self.frame = self.frame.saturating_add(phase / SUBFRAMES);
            self.fraction = phase % SUBFRAMES;
        }
        left[rendered..cx.frames].fill(I24::default());
        right[rendered..cx.frames].fill(I24::default());
        rendered
    }

    /// Preserve sub-frame phase across block and page boundaries, tempo edits
    /// and waits for a streaming decoder. Only confirmed EOF repeats the last sample.
    #[allow(
        clippy::arithmetic_side_effects,
        reason = "Local indices cover one block. Interpolation remains within the signed Q23 endpoints."
    )]
    fn render_varispeed(
        &mut self,
        extent: Extent,
        scratch: &mut PcmScratch,
        cx: &mut ProcessContext<'_, '_, Message, I24>,
    ) -> usize {
        let available = if self.playing {
            extent.frames.saturating_sub(self.frame)
        } else {
            0
        };
        if self.pitch == Pitch::default() && self.fraction == 0 {
            let count = available.min(cx.frames);
            let pcm = self
                .pcm
                .read_frames(self.frame, &mut scratch[..count * FRAME_BYTES]);
            let mut sampler = StereoSampler::from_pcm16le(pcm).expect("complete stereo frames");
            sampler.trigger();
            sampler.process(cx);
            self.frame = self.frame.saturating_add(count);
            return count;
        }
        let count = available.min(Pitch::WINDOW);
        let pcm = self
            .pcm
            .read_frames(self.frame, &mut scratch[..count * FRAME_BYTES]);
        let (samples, _) = pcm.as_chunks::<FRAME_BYTES>();
        let [left, right] = &mut *cx.outputs else {
            unreachable!("stereo deck outlets")
        };
        let mut phase = self.fraction;
        let mut rendered = 0;
        for (l, r) in left.iter_mut().zip(&mut **right).take(cx.frames) {
            let at = phase / SUBFRAMES;
            let Some(a) = samples.get(at) else { break };
            let fraction = i64::try_from(phase % SUBFRAMES).expect("sub-frame fraction");
            let b = match samples.get(at + 1) {
                Some(next) => next,
                None if fraction == 0 || extent.complete => a,
                None => break,
            };
            let interpolate = |a: i16, b: i16| {
                let delta = i64::from(b) - i64::from(a);
                let sample = (i64::from(a) << 8) + delta * fraction * 256 / 10_000;
                I24::new_unchecked(i32::try_from(sample).expect("interpolated PCM16 in Q23"))
            };
            *l = interpolate(
                i16::from_le_bytes([a[0], a[1]]),
                i16::from_le_bytes([b[0], b[1]]),
            );
            *r = interpolate(
                i16::from_le_bytes([a[2], a[3]]),
                i16::from_le_bytes([b[2], b[3]]),
            );
            phase += self.pitch.step();
            rendered += 1;
        }
        left[rendered..cx.frames].fill(I24::default());
        right[rendered..cx.frames].fill(I24::default());
        self.frame = self.frame.saturating_add(phase / SUBFRAMES);
        self.fraction = phase % SUBFRAMES;
        rendered
    }
}
