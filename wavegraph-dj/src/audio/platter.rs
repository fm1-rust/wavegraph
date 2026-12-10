//! The platter top moves the source cursor. The rim bends playback around the tempo fader.

use super::{
    Deck, DeckFx, Extent, FRAME_BYTES, FRAMES, I24, Jog, Message, Pitch, ProcessContext,
    SAMPLE_RATE, SUBFRAMES, pitch::interpolate,
};
use wavegraph_media::CHUNK_FRAMES;

// Mix Ultra mapping: 248 encoder ticks per revolution at 33⅓ RPM.
const FRAMES_PER_TICK: u32 = (SAMPLE_RATE * 9) / (5 * 248);
// Spread each packet's displacement over 8.7 ms so a turn produces continuous PCM.
const SCRUB_FRAMES: usize = 3 * FRAMES;

#[derive(Clone, Default)]
pub(super) struct Platter {
    touched: bool,
    target: usize,
    remaining: usize,
    bend: i16,
    sustain: usize,
}

impl Platter {
    pub(super) fn destination(&self, frame: usize) -> usize {
        if self.remaining != 0 {
            self.target
        } else {
            frame
        }
    }

    pub(super) fn scrubbing(&self) -> bool {
        self.touched || self.remaining != 0
    }

    pub(super) fn clear_bend(&mut self) {
        self.bend = 0;
        self.sustain = 0;
    }

    pub(super) fn playback_pitch(&mut self, fader: Pitch, frames: usize) -> Pitch {
        if self.bend == 0 {
            return fader;
        }
        let rate = fader.bent(self.bend);
        let release = frames.saturating_sub(self.sustain);
        self.sustain = self.sustain.saturating_sub(frames);
        // At full bend the release lasts about 110 ms on the output clock.
        let decay = i16::try_from(release.div_ceil(8)).unwrap_or(i16::MAX);
        self.bend = self
            .bend
            .saturating_sub(self.bend.clamp(decay.saturating_neg(), decay));
        rate
    }
}

impl Deck {
    pub(super) fn jog(&mut self, gesture: Jog, shifted: bool, extent: Extent, fx: &mut DeckFx<'_>) {
        let (ticks, frames_per_tick) = match gesture {
            Jog::Touch(touched) => {
                if touched && !self.platter.touched {
                    self.platter.clear_bend();
                    self.stretcher.reset();
                    fx.reset();
                    self.tail_frame = None;
                }
                self.platter.touched = touched;
                return;
            }
            Jog::Ring(0) | Jog::Top(0) => return,
            Jog::Ring(ticks) | Jog::Top(ticks) if shifted => (ticks, 4 * FRAMES_PER_TICK),
            Jog::Ring(ticks) if self.playing && !self.platter.touched => {
                let bend = i16::from(ticks).saturating_mul(120);
                self.platter.bend = self
                    .platter
                    .bend
                    .saturating_add(bend)
                    .clamp(-Pitch::MAX_BEND, Pitch::MAX_BEND);
                self.platter.sustain = SAMPLE_RATE as usize / 16;
                return;
            }
            Jog::Ring(ticks) => (ticks, FRAMES_PER_TICK / 4),
            Jog::Top(ticks) => (ticks, FRAMES_PER_TICK),
        };
        self.frame = self.frame.min(extent.frames);
        let target = self
            .platter
            .destination(self.frame)
            .saturating_add_signed(
                isize::from(ticks)
                    .saturating_mul(isize::try_from(frames_per_tick).expect("short wheel step")),
            )
            .min(extent.frames);
        self.platter.target = target;
        self.platter.remaining = if target == self.frame && self.fraction == 0 {
            0
        } else {
            SCRUB_FRAMES
        };
        self.platter.clear_bend();
        self.stretcher.reset();
        self.tail_frame = None;
    }

    #[allow(
        clippy::arithmetic_side_effects,
        reason = "A packet ramp interpolates between two decoded frames; both phase endpoints are nonnegative."
    )]
    pub(super) fn render_platter(
        &mut self,
        extent: Extent,
        cx: &mut ProcessContext<'_, '_, Message, I24>,
    ) -> usize {
        let [left, right] = &mut *cx.outputs else {
            unreachable!("stereo deck outlets")
        };
        let count = cx.frames.min(self.platter.remaining);
        left[count..cx.frames].fill(I24::default());
        right[count..cx.frames].fill(I24::default());
        if count == 0 {
            return 0;
        }
        // Absolute phase in 1/10000 of a frame fits centuries of stereo PCM.
        let unit = i64::try_from(SUBFRAMES).expect("fixed subframe scale");
        let phase_at = |frame| {
            i64::try_from(frame)
                .unwrap_or(i64::MAX)
                .saturating_mul(unit)
        };
        let mut phase =
            phase_at(self.frame).saturating_add(i64::try_from(self.fraction).expect("subframe"));
        let step = (phase_at(self.platter.target) - phase)
            / i64::try_from(self.platter.remaining).expect("short jog ramp");
        let mut page_index = usize::MAX;
        let mut page: &[[u8; FRAME_BYTES]] = &[];
        for (l, r) in left[..count].iter_mut().zip(&mut right[..count]) {
            let at = usize::try_from(phase / unit)
                .expect("decoded frame")
                .min(extent.frames.saturating_sub(1));
            if at / CHUNK_FRAMES != page_index {
                page_index = at / CHUNK_FRAMES;
                page = self
                    .pcm
                    .chunk(page_index)
                    .expect("published PCM page")
                    .as_chunks()
                    .0;
            }
            let offset = at % CHUNK_FRAMES;
            let a = &page[offset];
            let b = page
                .get(offset + 1)
                .or_else(|| {
                    if at + 1 < extent.frames {
                        self.pcm.chunk(page_index + 1)?.first_chunk()
                    } else {
                        None
                    }
                })
                .unwrap_or(a);
            [*l, *r] = interpolate(a, b, phase % unit);
            phase += step;
        }
        self.platter.remaining -= count;
        if self.platter.remaining == 0 {
            self.frame = self.platter.target;
            self.fraction = 0;
        } else {
            self.frame = usize::try_from(phase / unit).expect("decoded frame");
            self.fraction = usize::try_from(phase % unit).expect("subframe");
        }
        count
    }
}
