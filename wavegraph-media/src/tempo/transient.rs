//! Locate the leading edge of the first attack at PCM frame resolution.

const HISTORY: usize = 256; // One millisecond at up to 192 kHz plus the trigger.

/// Record the first crossing of successively louder thresholds. Eight
/// milliseconds of lookahead then cost ten timestamps at any sample rate.
#[derive(Debug)]
struct Attack {
    trigger: usize,
    next_level: u32,
    crossings: [usize; 10],
    count: usize,
    peak: u32,
    late_peak: u32,
}

impl Attack {
    fn observe(&mut self, frame: usize, peak: u32) {
        self.peak = self.peak.max(peak);
        while peak >= self.next_level {
            // Starting at 64 PCM units or higher, unity (32768) is the last
            // possible crossing. A single sample can cross several thresholds.
            self.crossings[self.count] = frame;
            self.count = self.count.saturating_add(1);
            self.next_level = self.next_level.saturating_mul(2);
        }
    }
}

#[derive(Debug)]
pub(super) struct FirstTransient {
    history: [u16; HISTORY],
    frames: usize,
    noise_sum: u32,
    noise_shift: u32,
    ms: usize,
    bin_frames: usize,
    peak: u32,
    previous_peak: u32,
    attack: Option<Attack>,
    pub(super) anchor: Option<usize>,
}

#[allow(
    clippy::arithmetic_side_effects,
    reason = "A rectified PCM16 level fits u16. The background sum is bounded by 32768 times its smoothing period."
)]
impl FirstTransient {
    pub(super) const fn new(rate: u32) -> Self {
        Self {
            history: [0; HISTORY],
            frames: 0,
            noise_sum: 0,
            noise_shift: (rate / 25).ilog2(),
            ms: rate.div_ceil(1000) as usize,
            bin_frames: 0,
            peak: 0,
            previous_peak: 0,
            attack: None,
            anchor: None,
        }
    }

    pub(super) fn push(&mut self, [left, right]: [i16; 2]) {
        let sample = left.unsigned_abs().max(right.unsigned_abs());
        let level = u32::from(sample);
        let frame = self.frames;
        self.history[frame % HISTORY] = sample;
        self.frames = self.frames.saturating_add(1);

        let noise = self.noise_sum >> self.noise_shift;
        if let Some(attack) = &mut self.attack {
            attack.observe(frame, level);
            if frame.saturating_sub(attack.trigger) >= 6 * self.ms {
                attack.late_peak = attack.late_peak.max(level);
            }
            if frame.saturating_sub(attack.trigger) >= 8 * self.ms {
                self.finish();
            }
        } else if level >= 192.max(2 * noise + noise / 2) && level >= 2 * self.previous_peak + 32 {
            // Require a fast rise as well as level above the surrounding audio.
            // The absolute trigger is below -44 dBFS; a quiet drum can lead.
            let mut attack = Attack {
                trigger: frame,
                next_level: 64.max(noise + noise / 2),
                crossings: [0; 10],
                count: 0,
                peak: 0,
                late_peak: 0,
            };
            for at in frame.saturating_sub(self.ms)..=frame {
                attack.observe(at, u32::from(self.history[at % HISTORY]));
            }
            self.attack = Some(attack);
        }
        self.noise_sum = self.noise_sum - noise + level;
        self.peak = self.peak.max(level);
        self.bin_frames += 1;
        if self.bin_frames == self.ms {
            self.previous_peak = self.peak;
            self.peak = 0;
            self.bin_frames = 0;
        }
    }

    pub(super) fn finish(&mut self) {
        let Some(attack) = self.attack.take() else {
            return;
        };
        // Use a threshold 12–18 dB below the confirmed peak, above the measured
        // background. Quiet codec pre-echo can trigger the search while the
        // leading edge of the much stronger attack still supplies its frame.
        let highest = attack.count.saturating_sub(1);
        let leading = attack.crossings[highest.saturating_sub(2)];
        // At file start there is no prior noise measurement. Let a quiet,
        // steady opening establish that floor; a decaying hit can cue frame 0.
        let steady_opening = attack.trigger < self.ms
            && attack.peak < 1536
            && 4 * attack.late_peak >= 3 * attack.peak;
        if !steady_opening && attack.crossings[highest].saturating_sub(leading) <= 4 * self.ms {
            self.anchor = Some(leading);
        }
    }
}
