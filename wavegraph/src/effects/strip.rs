//! Two serial inserts followed by the FM-1 flanger, pattern filter and slicer.

use super::{Options, cc_scale, eq_db, set};
use wavegraph_fx::{
    BeatClock, BeatFx, Chorus, ChorusControls, EqControls, Flanger, FlangerControls, Message,
    PatternFilter, PatternFilterControls, Phaser, PhaserControls, Saturator, SaturatorControls,
    SidechainDucker, Slicer, SlicerControls, StepPattern, ThreeBandEq,
};
use wavegraph_lfo::Phase;
use wavegraph_sample::I24;

enum Insert {
    None,
    Saturator(Saturator, SaturatorControls),
    Compressor(SidechainDucker),
    Phaser(Phaser, PhaserControls),
    Flanger(Flanger, FlangerControls),
    Chorus(Box<Chorus>, ChorusControls),
    Eq(ThreeBandEq, EqControls),
}

impl Insert {
    fn new(kind: &str, rate: u32) -> Result<Self, String> {
        Ok(match kind {
            "none" => Self::None,
            "saturator" => {
                let controls = SaturatorControls {
                    drive: 80,
                    mix: 96,
                    level: 28,
                    ..SaturatorControls::INITIAL
                };
                let mut fx = Saturator::new();
                fx.set_controls(controls);
                Self::Saturator(fx, controls)
            }
            "compressor" => {
                let mut fx =
                    SidechainDucker::new(rate, 32, 176).ok_or("invalid compressor rate")?;
                set::<_, _, 2, 1>(&mut fx, Message::SidechainDepth(75));
                set::<_, _, 2, 1>(&mut fx, Message::SidechainHz(180));
                Self::Compressor(fx)
            }
            "phaser" => Self::Phaser(
                Phaser::new(rate).ok_or("invalid phaser rate")?,
                PhaserControls::INITIAL,
            ),
            "flanger" => Self::Flanger(
                Flanger::new(rate).ok_or("invalid flanger rate")?,
                FlangerControls::INITIAL,
            ),
            #[allow(
                clippy::cast_precision_loss,
                reason = "Desktop audio sample rates fit exactly in f32"
            )]
            "chorus" => Self::Chorus(
                Box::new(Chorus::new(1.0 / rate as f32)),
                ChorusControls::INITIAL,
            ),
            "eq" => Self::Eq(
                ThreeBandEq::new(rate).ok_or("invalid EQ rate")?,
                EqControls::INITIAL,
            ),
            _ => return Err(format!("unknown strip insert {kind}")),
        })
    }

    fn render(&mut self, samples: &mut [I24], key: &[I24]) {
        match self {
            Self::None => {}
            Self::Saturator(fx, _) => fx.process_in_place(samples),
            Self::Compressor(fx) => fx.process_in_place(samples, Some(key)),
            Self::Phaser(fx, _) => fx.process_in_place(samples),
            Self::Flanger(fx, _) => samples.iter_mut().for_each(|s| *s = fx.tick(*s)),
            Self::Chorus(fx, _) => samples.iter_mut().for_each(|s| *s = fx.tick(*s)),
            Self::Eq(fx, _) => samples.iter_mut().for_each(|s| *s = fx.tick(*s)),
        }
    }

    fn enable(&mut self, enabled: bool) {
        match self {
            Self::None => {}
            Self::Saturator(fx, controls) => {
                controls.enabled = enabled;
                fx.set_controls(*controls)
            }
            Self::Compressor(fx) => set::<_, _, 2, 1>(fx, Message::Enabled(enabled)),
            Self::Phaser(fx, controls) => {
                controls.enabled = enabled;
                fx.set_controls(*controls)
            }
            Self::Flanger(fx, controls) => {
                controls.enabled = enabled;
                fx.set_controls(*controls)
            }
            Self::Chorus(fx, controls) => {
                controls.enabled = enabled;
                fx.set_controls(*controls)
            }
            Self::Eq(fx, controls) => {
                controls.enabled = enabled;
                fx.set_controls(*controls)
            }
        }
    }

    fn amount(&mut self, value: u8) {
        match self {
            Self::None => {}
            Self::Saturator(fx, controls) => {
                controls.drive = value;
                fx.set_controls(*controls)
            }
            Self::Compressor(fx) => {
                set::<_, _, 2, 1>(fx, Message::SidechainDepth(cc_scale(value, 100)))
            }
            Self::Phaser(fx, controls) => {
                controls.mix = value;
                fx.set_controls(*controls)
            }
            Self::Flanger(fx, controls) => {
                controls.mix = value;
                fx.set_controls(*controls)
            }
            Self::Chorus(fx, controls) => {
                controls.mix = cc_scale(value, 100);
                fx.set_controls(*controls)
            }
            Self::Eq(fx, controls) => {
                controls.db[1] = eq_db(value);
                fx.set_controls(*controls);
            }
        }
    }
}

pub(super) struct Strip {
    rate: u32,
    slots: [Insert; 2],
    clock: BeatClock,
    paused: bool,
    flanger: Flanger,
    flanger_controls: FlangerControls,
    filter: PatternFilter,
    filter_controls: PatternFilterControls,
    filter_pattern: StepPattern,
    filter_phase: Phase,
    last_step: Option<u8>,
    slicer: Slicer,
    slicer_controls: SlicerControls,
}

impl Strip {
    pub(super) fn new(options: &mut Options<'_>, rate: u32, bpm: u16) -> Result<Self, String> {
        let slots = [
            Insert::new(options.take("slot1").unwrap_or("none"), rate)?,
            Insert::new(options.take("slot2").unwrap_or("none"), rate)?,
        ];
        let clock = BeatClock {
            bpm,
            beats: options.division()?,
        };
        let mut flanger = Flanger::new(rate).ok_or("invalid flanger rate")?;
        let flanger_controls = FlangerControls {
            enabled: options.switch("flanger", false)?,
            ..FlangerControls::INITIAL
        };
        flanger.set_controls(flanger_controls);
        flanger.sync(clock, Some(0));
        let mut filter = PatternFilter::new(rate).ok_or("invalid filter rate")?;
        let filter_controls = PatternFilterControls {
            enabled: options.switch("filter", false)?,
            ..PatternFilterControls::INITIAL
        };
        filter.set_controls(filter_controls);
        let filter_pattern = options.pattern("filter-pattern", StepPattern::from_bits(0x1111))?;
        let mut filter_phase = Phase::default();
        filter_phase.control(clock.lfo(rate, Some(0)));
        let mut slicer = Slicer::new(rate).ok_or("invalid slicer rate")?;
        let slicer_controls = SlicerControls {
            enabled: options.switch("slicer", false)?,
            ..SlicerControls::INITIAL
        };
        slicer.set_controls(slicer_controls);
        slicer.set_pattern(options.pattern("slice-pattern", StepPattern::FIRST_HALF)?);
        slicer.sync(clock, Some(0));
        Ok(Self {
            rate,
            slots,
            clock,
            paused: false,
            flanger,
            flanger_controls,
            filter,
            filter_controls,
            filter_pattern,
            filter_phase,
            last_step: None,
            slicer,
            slicer_controls,
        })
    }

    pub(super) fn restart(&mut self) {
        self.paused = false;
        self.sync_phase(Some(0));
        self.last_step = None;
    }

    pub(super) fn set_tempo(&mut self, bpm: u16) {
        self.clock.bpm = bpm;
        self.sync_phase(None);
    }

    pub(super) fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
        self.sync_phase(None);
    }

    fn sync_phase(&mut self, phase: Option<u32>) {
        let mut clock = self.clock;
        if self.paused {
            clock.bpm = 0;
        }
        self.flanger.sync(clock, phase);
        self.slicer.sync(clock, phase);
        self.filter_phase.control(clock.lfo(self.rate, phase));
    }

    /// FM-1 clip CC20 modulates the first insert's Saturator, in Q7 units.
    pub(super) fn clip_shape(&mut self, value: u8) {
        if let Insert::Saturator(fx, controls) = &mut self.slots[0] {
            controls.shape = value.saturating_add(value >> 6);
            fx.set_controls(*controls);
        }
    }

    pub(super) fn control(&mut self, cc: u8, value: u8) {
        let enabled = value >= 64;
        match cc {
            16 | 17 => self.slots[usize::from(cc.saturating_sub(16))].amount(value),
            80 | 81 => self.slots[usize::from(cc.saturating_sub(80))].enable(enabled),
            82 | 85 => {
                if cc == 82 {
                    self.flanger_controls.enabled = enabled;
                } else {
                    self.flanger_controls.mix = value;
                }
                self.flanger.set_controls(self.flanger_controls);
            }
            83 => {
                self.filter_controls.enabled = enabled;
                self.filter.set_enabled(enabled);
                self.last_step = None;
            }
            86 => {
                self.filter_controls.amount = value;
                self.filter.set_controls(self.filter_controls);
            }
            84 | 87 => {
                if cc == 84 {
                    self.slicer_controls.enabled = enabled;
                } else {
                    self.slicer_controls.depth = value;
                }
                self.slicer.set_controls(self.slicer_controls);
            }
            _ => {}
        }
    }

    pub(super) fn render(&mut self, samples: &mut [I24], key: &[I24]) {
        for slot in &mut self.slots {
            slot.render(samples, key);
        }
        for s in samples.iter_mut() {
            *s = self.flanger.tick(*s);
        }
        if self.filter_controls.enabled {
            for s in samples.iter_mut() {
                let step = Slicer::step_at(self.filter_phase.position());
                if self.last_step != Some(step) && self.filter_pattern.active(step) {
                    self.filter.trigger(127);
                }
                self.last_step = Some(step);
                *s = self.filter.tick(*s);
                self.filter_phase.advance(1);
            }
        } else {
            self.filter.bypass_in_place(samples);
            self.filter_phase.advance(samples.len());
        }
        self.slicer.process_in_place(samples);
    }
}
