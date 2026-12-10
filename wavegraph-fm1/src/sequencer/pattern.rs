//! FM-1 strip assignments and automation for the shared factory clips.

use crate::{bass, instrument::Part, panel::Channel};
use wavegraph_patterns::Bank;
pub(crate) use wavegraph_patterns::{SLOTS, TICKS_PER_BAR as BAR};
pub(crate) type Clip = wavegraph_patterns::Clip<'static>;

pub(crate) const STEPS: usize = 64;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Slot(u8);

/// One four-bit pattern selection per strip. The panel and DSP copy this in every snapshot.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct ChannelSlots(u16);

impl ChannelSlots {
    pub(super) const FIRST: Self = Self(0);

    pub(super) fn get(self, channel: Channel) -> Slot {
        Slot(((self.0 >> ((channel as u8) << 2)) & 15) as u8)
    }

    pub(super) fn set(&mut self, channel: Channel, slot: Slot) {
        let shift = (channel as u8) << 2;
        self.0 = (self.0 & !(15 << shift)) | (u16::from(slot.0) << shift);
    }
}

const _: () = assert!(crate::panel::CHANNELS <= 4 && SLOTS <= 16);

impl Slot {
    pub(crate) const FIRST: Self = Self(0);
    /// Physical white keys in ascending pitch, shared with the sixteen-step editor.
    pub(crate) const KEYS: [(u8, Self); SLOTS] = {
        let mut keys = [(0, Self::FIRST); SLOTS];
        let mut slot = 0u8;
        while (slot as usize) < SLOTS {
            let i = slot as usize;
            keys[i] = (crate::fx::STEP_KEYS[i], Self(slot));
            slot = slot.saturating_add(1);
        }
        keys
    };

    pub(crate) const fn index(self) -> u8 {
        self.0
    }

    pub(crate) fn at(index: u8) -> Self {
        Self::KEYS[usize::from(index)].1
    }

    pub(crate) fn number(self) -> u8 {
        self.0.saturating_add(1)
    }

    #[cfg(test)]
    pub(crate) fn clip(self, part: Part, channel: Channel) -> Clip {
        self.factory_clip(part, channel, false)
    }

    #[allow(
        clippy::arithmetic_side_effects,
        reason = "All bank and slot indices fit the factory directory."
    )]
    pub(crate) fn factory_clip(self, part: Part, channel: Channel, house_m7: bool) -> Clip {
        let bank = match part {
            Part::Mono => Bank::Mono,
            Part::Organ | Part::Sampler if house_m7 => Bank::HouseM7,
            Part::Organ | Part::Fm | Part::Polysynth => Bank::Organ,
            Part::Bass if channel == Channel::Two => Bank::Tb303High,
            Part::Bass => Bank::Tb303Low,
            Part::Tr909 => Bank::Tr909,
            Part::Tr808 => Bank::Tr808,
            Part::Supersaw | Part::Hoover => Bank::Supersaw,
            Part::Wavetable => Bank::Wavetable,
            Part::Sampler => Bank::Sampler,
        };
        super::bank::clip(bank as usize * SLOTS + usize::from(self.0))
    }
}

/// Last value actually written by each 303 automation lane (255 means untouched).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Automation {
    cc: [u8; bass::AUTOMATION_COUNT],
    /// Local clip contribution to the slot-one Saturator (Q7).
    pub(crate) shape_offset: u8,
}

impl Automation {
    pub(crate) const EMPTY: Self = Self {
        cc: [255; bass::AUTOMATION_COUNT],
        shape_offset: 0,
    };

    pub(crate) fn set(&mut self, cc: u8, value: u8) {
        if cc == 121 {
            // Reset All Controllers also retires the receiver's external delay state.
            self.cc[bass::CONTROLLERS.len()..].fill(255);
        } else if let Some(i) = bass::automation_ccs().position(|n| n == cc) {
            self.cc[i] = value;
        }
    }

    pub(crate) fn get(self, cc: u8) -> Option<u8> {
        let i = bass::automation_ccs().position(|n| n == cc)?;
        (self.cc[i] < 128).then_some(self.cc[i])
    }

    pub(crate) fn values(self) -> impl Iterator<Item = (u8, u8)> {
        bass::automation_ccs()
            .zip(self.cc)
            .filter(|&(_, v)| v < 128)
    }
}
