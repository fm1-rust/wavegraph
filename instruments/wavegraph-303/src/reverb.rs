//! A mono send and stereo plate return for use alongside the bass voice.
//!
//! [`Reverb`] follows the delay network in [CHOMPI x0x], based on Jon
//! Dattorro's [plate reverberator, Fig. 1]. It is a separate effect that the
//! host can feed from one or several instruments. [`Reverb::process_add`]
//! adds only the reflected sound to the supplied stereo mix. Continue feeding
//! zero input after a note ends to hear the stored energy decay.
//!
//! # How an impulse becomes a stereo tail
//!
//! 1. A pre-delay separates the first return from the dry sound. Two cascaded
//!    low-pass stages limit the bandwidth of the send. Four fixed allpass
//!    stages redistribute a transient over time while preserving its ideal
//!    magnitude response.
//! 2. The diffused signal enters two cross-coupled delay paths, the **tank**.
//!    Each takes feedback from the end of the other. One slowly varying
//!    allpass delay in each path (0.60 and 0.83 cycles/second) shifts the
//!    spacing of reflections. Low-pass damping inside each path removes more
//!    high-frequency energy with every trip around the loop.
//! 3. Each output sums seven signed taps from both paths. Different read
//!    offsets in the left and right sums turn a mono send into a stereo field.
//!
//! [`Reverb::set_size`] moves several controls together. From size 0 to 1,
//! the pre-delay grows from 10 to 40 ms, the tank delay scale grows from
//! 0.75 to 1.25, and the nominal 60 dB decay time grows from 0.4 to about
//! 6 s. Input bandwidth and tank damping cutoffs decrease as the room grows.
//! These are parameters of the CHOMPI algorithm. The actual decay depends
//! on frequency and on the feedback gain limit.
//!
//! # Storage and block processing
//!
//! Reserve scratch space once. [`Reverb::storage_frames`] counts mono `f32`
//! slots for a given sample rate and largest desired size. The same mutable
//! slice holds the processing history across calls, including between blocks
//! of different lengths. A host can supply a static buffer or a heap buffer.
//!
//! ```
//! use wavegraph_303::reverb::{Reverb, StereoFrame};
//!
//! let rate = 48_000.0;
//! let samples = Reverb::storage_frames(rate, 1.0).expect("supported rate");
//! let mut scratch = vec![0.0; samples];
//! let mut plate = Reverb::new(rate, &mut scratch).unwrap();
//! plate.set_size(0.5);
//!
//! let mut send = [0.0; 128];
//! send[0] = 1.0;
//! let mut mix = [StereoFrame::default(); 128];
//! mix[0] = StereoFrame { left: 1.0, right: 1.0 }; // Existing dry signal.
//! plate.process_add(&send, &mut mix)?;
//! assert_eq!(mix[0].left, 1.0); // First reflection is still in the pre-delay.
//! # Ok::<(), wavegraph_303::reverb::LengthMismatch>(())
//! ```
//!
//! [CHOMPI x0x]: https://github.com/theotherson/chompi-x0x/blob/40ec807728d4f5fbc9324d1bf41f76fb75f58854/code/src/x0x/fx.h#L379-L510
//! [plate reverberator, Fig. 1]: https://aes.org/publications/elibrary/elibrary-page/?id=10160

use crate::dsp::{fast_exp2, fast_sin, tau_to_coef};
use core::{f32::consts::PI, mem};

/// A pair of left and right audio samples.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct StereoFrame {
    /// Left channel.
    pub left: f32,
    /// Right channel.
    pub right: f32,
}

/// The mono input and stereo output have different frame counts.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LengthMismatch;

impl core::fmt::Display for LengthMismatch {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("audio buffers have different frame counts")
    }
}

impl core::error::Error for LengthMismatch {}

// Delay lengths in samples at the Dattorro reference rate.
const RATE: f32 = 29_761.0;
const PRE: f32 = 0.04 * RATE / 1.25 + 1.0;
const INPUT: [f32; 4] = [142.0, 107.0, 379.0, 277.0];
// Modulated allpass, first delay, tank allpass and second delay in each half.
const TANK: [[f32; 4]; 2] = [
    [672.0, 4453.0, 1800.0, 3720.0],
    [908.0, 4217.0, 2656.0, 3163.0],
];

struct Layout {
    scale: f32,
    max_scale: f32,
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::arithmetic_side_effects,
    reason = "Nonnegative delay lengths truncate to whole samples; each original ring has at least 64 slots."
)]
impl Layout {
    const fn new(rate: f32, max_size: f32) -> Option<Self> {
        if !(rate.is_finite() && rate > 0.0 && max_size >= 0.0 && max_size <= 1.0) {
            return None;
        }
        Some(Self {
            scale: rate / RATE,
            max_scale: 0.75 + 0.5 * max_size,
        })
    }

    const fn line(&self, base: f32) -> usize {
        ((base * self.scale * self.max_scale) as usize).saturating_add(64)
    }

    const fn diffuser(&self, base: f32) -> usize {
        // The four input delays never change with room size. Preserve the
        // effective delay of the original ring, including a full lap when
        // the read and write positions coincide.
        let ring = self.line(base);
        let delay = (base * self.scale) as usize % ring;
        if delay == 0 { ring } else { delay }
    }

    const fn frames(&self) -> Option<usize> {
        let mut total = self.line(PRE);
        let mut i = 0;
        while i < INPUT.len() {
            total = total
                .saturating_add(self.diffuser(INPUT[i]))
                .saturating_add(self.line(TANK[0][i]))
                .saturating_add(self.line(TANK[1][i]));
            i += 1;
        }
        if total > Reverb::FRAMES {
            None
        } else {
            Some(total)
        }
    }
}

/// Dattorro plate reverb. Its delay lines borrow disjoint regions of caller-owned storage.
#[derive(Debug)]
pub struct Reverb<'a> {
    rate: f32,
    scale: f32,
    output_taps: [[usize; 7]; 2],
    increments: [f32; 2],
    size: f32,
    max_size: f32,
    decay: f32,
    damp: f32,
    bandwidth: f32,
    bw1: f32,
    bw2: f32,
    pre: Line<'a>,
    input: [Line<'a>; 4],
    tank: [Half<'a>; 2],
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    clippy::arithmetic_side_effects,
    reason = "Line lengths truncate fractional frames as in CHOMPI; construction bounds their sum to 65536."
)]
impl<'a> Reverb<'a> {
    /// Size of the original reverb's mono scratch buffer, in samples.
    pub const FRAMES: usize = 65_536;

    /// Number of scratch samples needed by [`Self::with_max_size`], or
    /// `None` for an invalid rate, size or total exceeding [`Self::FRAMES`].
    #[must_use]
    pub const fn storage_frames(rate: f32, max_size: f32) -> Option<usize> {
        match Layout::new(rate, max_size) {
            Some(layout) => layout.frames(),
            None => None,
        }
    }

    /// Initialize the tank for this sample rate. Lower rates can supply a shorter
    /// buffer. Returns `None` if the lines exceed the storage or the original
    /// maximum of 65,536 samples.
    pub fn new(rate: f32, storage: &'a mut [f32]) -> Option<Self> {
        Self::with_max_size(rate, storage, 1.0)
    }

    /// Reserve delay storage up to `max_size` (0..=1). Clear the portion of
    /// `storage` used by the effect. Subsequent size edits clamp to the limit.
    /// Returns `None` if the requested layout or buffer length is unsupported.
    ///
    /// The tank and output tap delays use the requested room size. An input
    /// diffuser whose nominal delay exceeds its reserved ring wraps to a
    /// shorter delay. A smaller allocation can therefore change the sound.
    pub fn with_max_size(rate: f32, storage: &'a mut [f32], max_size: f32) -> Option<Self> {
        let layout = Layout::new(rate, max_size)?;
        let mut rest = storage.get_mut(..layout.frames()?)?;
        rest.fill(0.0);

        // Each line takes ownership of the next disjoint slice. The tank
        // can retain independent write cursors without copying samples.
        let mut take = |capacity| {
            let (buf, tail) = mem::take(&mut rest).split_at_mut(capacity);
            rest = tail;
            Line {
                buf,
                len: 0,
                pos: 0,
            }
        };
        let pre = take(layout.line(PRE));
        let input = INPUT.map(|base| take(layout.diffuser(base)));
        let [first, second] = TANK.map(|bases| {
            let [mod_ap, d1, ap, d2] = bases.map(|base| take(layout.line(base)));
            Half {
                mod_ap,
                d1,
                ap,
                d2,
                lp: 0.0,
                phase: 0.0,
            }
        });
        let mut rv = Self {
            rate,
            scale: layout.scale,
            output_taps: [[0; 7]; 2],
            increments: [0.6 / rate, 0.83 / rate],
            size: -1.0,
            max_size,
            decay: 0.5,
            damp: 0.5,
            bandwidth: 0.5,
            bw1: 0.0,
            bw2: 0.0,
            pre,
            input,
            tank: [first, second],
        };
        rv.tank[1].phase = 0.25;
        rv.set_size(0.5);
        Some(rv)
    }

    /// Set room size with a finite value from zero to one. Values clamp to
    /// the reserved maximum. Changes smaller than 0.0001 are ignored. A
    /// size edit moves the read taps while preserving the tank history.
    pub fn set_size(&mut self, size: f32) {
        let size = size.clamp(0.0, self.max_size);
        if (size - self.size).abs() < 1e-4 {
            return;
        }
        self.size = size;

        // Tables are in reference-rate samples. First preserve their times
        // at this rate, then stretch only the tank and its output taps.
        let sc = 0.75 + 0.5 * size;
        let rt60 = 0.4 * fast_exp2(3.9 * size);
        let mut loop_length = 0.0;
        for (half, bases) in self.tank.iter_mut().zip(TANK) {
            let [mod_ap, d1, ap, d2] = bases.map(|base| (base * self.scale * sc) as usize);
            half.mod_ap.len = mod_ap;
            half.d1.len = d1;
            half.ap.len = ap;
            half.d2.len = d2;
            loop_length += (mod_ap + d1 + ap + d2) as f32;
        }

        // RT60 is the target time for amplitude to fall to 0.001. A round
        // trip of L frames encounters four decay multipliers. At rate F,
        // d^(4*RT60*F/L) = 10^-3 gives d = 10^(-3*L/(4*RT60*F)).
        let exponent = -3.0 * loop_length / (4.0 * rt60 * self.rate);
        self.decay = crate::dsp::decay_exp(exponent * core::f32::consts::LN_10).min(0.97);

        self.pre.len = ((0.01 + 0.03 * size) * self.rate) as usize;
        self.damp = tau_to_coef(1.0 / (2.0 * PI * (6000.0 - 3500.0 * size)), self.rate);
        self.bandwidth = tau_to_coef(1.0 / (2.0 * PI * (8000.0 - 3000.0 * size)), self.rate);

        // Each output tap is shorter than its tank line in TANK and uses the
        // same scale. Fixed reads only need to wrap the write cursor once.
        let k = self.scale * sc;
        self.output_taps = [
            [266.0, 2974.0, 1913.0, 1996.0, 1990.0, 187.0, 1066.0],
            [353.0, 3627.0, 1228.0, 2673.0, 2111.0, 335.0, 121.0],
        ]
        .map(|row| row.map(|tap| (tap * k) as usize));
    }

    /// Add the wet return to an existing stereo block.
    ///
    /// # Errors
    /// Returns [`LengthMismatch`] before processing if the block lengths differ.
    // SAFETY: the FM-1 startup copies this hot loop into executable SRAM.
    #[cfg_attr(
        all(target_os = "none", feature = "fm1-ram-code"),
        allow(unsafe_code),
        unsafe(link_section = ".data.wavegraph_audio"),
        inline(never)
    )]
    pub fn process_add(
        &mut self,
        input: &[f32],
        output: &mut [StereoFrame],
    ) -> Result<(), LengthMismatch> {
        if input.len() != output.len() {
            return Err(LengthMismatch);
        }

        for (&sample, out) in input.iter().zip(output) {
            let delayed = self.pre.read(self.pre.len);
            self.pre.write(sample);

            // Two cascaded one-poles smooth the send before the diffusers
            // spread each band-limited transient among many arrival times.
            self.bw1 += (delayed - self.bw1) * self.bandwidth;
            self.bw2 += (self.bw1 - self.bw2) * self.bandwidth;
            let mut x = self.bw2;
            for (line, gain) in self.input.iter_mut().zip([0.75, 0.75, 0.625, 0.625]) {
                x = line.allpass(x, gain, 0);
            }

            // Read both tank ends before advancing either feedback path.
            let [a, b] = &self.tank;
            let ends = [b.d2.read(b.d2.len), a.d2.read(a.d2.len)];
            for ((t, end), inc) in self.tank.iter_mut().zip(ends).zip(self.increments) {
                // Phase is in turns, so inc = modulation frequency / rate.
                // The varying tap needs fractional samples for smooth motion.
                t.phase += inc;
                if t.phase >= 1.0 {
                    t.phase -= 1.0;
                }
                let m = t.mod_ap.len as f32 + 16.0 * self.scale * fast_sin(t.phase);
                let d = t.mod_ap.read_frac(m);

                // One half-trip crosses two decay gains. This first one
                // feeds the opposite tank end into the modulated allpass.
                let v = (x + self.decay * end) + 0.7 * d;
                t.mod_ap.write(v);
                t.d1.write(d - 0.7 * v);

                // Damp the first delay, then apply the second decay gain
                // before the fixed allpass and the outgoing delay.
                t.lp += (t.d1.read(t.d1.len) - t.lp) * self.damp;
                t.d2.write(t.ap.allpass(t.lp * self.decay, -0.5, t.ap.len));
            }

            let [a, b] = &self.tank;
            let [l, r] = self.output_taps;
            let l = b.d1.read(l[0]) + b.d1.read(l[1]) - b.ap.read(l[2]) + b.d2.read(l[3])
                - a.d1.read(l[4])
                - a.ap.read(l[5])
                - a.d2.read(l[6]);
            let r = a.d1.read(r[0]) + a.d1.read(r[1]) - a.ap.read(r[2]) + a.d2.read(r[3])
                - b.d1.read(r[4])
                - b.ap.read(r[5])
                - b.d2.read(r[6]);
            out.left += 0.5 * l;
            out.right += 0.5 * r;
        }
        Ok(())
    }
}

#[derive(Debug)]
struct Half<'a> {
    mod_ap: Line<'a>,
    d1: Line<'a>,
    ap: Line<'a>,
    d2: Line<'a>,
    lp: f32,
    phase: f32,
}

#[derive(Debug)]
struct Line<'a> {
    buf: &'a mut [f32],
    len: usize,
    pos: usize,
}
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    clippy::arithmetic_side_effects,
    reason = "Each line is nonempty and uses nonnegative delays bounded by the validated layout."
)]
impl Line<'_> {
    fn index(&self, delay: usize) -> usize {
        debug_assert!(delay <= self.buf.len());
        if self.pos >= delay {
            self.pos - delay
        } else {
            self.buf.len() - (delay - self.pos)
        }
    }
    fn read(&self, delay: usize) -> f32 {
        self.buf[self.index(delay)]
    }
    fn read_frac(&self, delay: f32) -> f32 {
        let whole = delay as usize;
        let f = delay - whole as f32;
        let size = self.buf.len();
        let index = self.index(if whole > size { whole % size } else { whole });
        let older = (if index == 0 { size } else { index }) - 1;
        let a = self.buf[index];
        a + (self.buf[older] - a) * f
    }
    fn write(&mut self, x: f32) {
        self.buf[self.pos] = x;
        self.pos += 1;
        if self.pos == self.buf.len() {
            self.pos = 0;
        }
    }
    // If D delays by one traversal, d = D*v, v = x + gain*d, and
    // y = d - gain*v. Thus y/x = (D - gain)/(1 - gain*D), whose magnitude
    // is one for a fixed lossless delay. Delay zero in the packed input
    // diffusers reads the write slot before overwriting it, a full lap.
    fn allpass(&mut self, x: f32, gain: f32, delay: usize) -> f32 {
        let d = self.read(delay);
        let v = x + gain * d;
        self.write(v);
        d - gain * v
    }
}
