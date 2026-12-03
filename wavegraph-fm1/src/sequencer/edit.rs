//! Session edits to individual sixteenths of the flash-backed clips.
use super::{
    generate::{Packed, Preview},
    pattern::Slot,
};
use crate::{instrument::Part, panel::Channel};
use core::sync::atomic::{AtomicU8, AtomicU16, Ordering};
use wavegraph_dsp::midi::{MidiMessage, Note};

const VOICES: usize = 6;
const EDITED: u8 = 1 << 7;
const GENERATED: u8 = 1 << 6;
const BARS: usize = 16;
const GATE: u16 = 6; // eighths of one sixteenth
/// The alternate sampler bank predates the Polysynth and keeps its on-flash ID.
pub(super) const HOUSE_M7_BANK: u8 = 10;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Address {
    pub(crate) house_m7: bool,
    pub(crate) channel: Channel,
    pub(crate) part: Part,
    pub(crate) slot: Slot,
    pub(crate) bar: u8,
    pub(crate) step: u8,
}

impl Address {
    pub(super) fn bank_part(self) -> u8 {
        let part = self.part as u8;
        if self.part == Part::Sampler && self.house_m7 {
            HOUSE_M7_BANK
        } else if part >= HOUSE_M7_BANK {
            part.saturating_add(1)
        } else {
            part
        }
    }

    pub(super) fn bar_id(self) -> u16 {
        // The one-based slot guarantees a nonzero identity.
        (self.channel as u16) << 12
            | u16::from(self.bank_part()) << 8
            | u16::from(self.slot.number()) << 4
            | u16::from(self.bar)
    }
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Step {
    pub(super) mask: u8,
    pub(super) notes: [u16; VOICES],
}

impl Step {
    pub(crate) const EMPTY: Self = Self {
        mask: 0,
        notes: [0; VOICES],
    };

    #[inline(never)]
    pub(super) fn generated(part: Part, packed: Packed) -> Self {
        let [value, velocity] = packed.0.to_le_bytes();
        if !part.is_kit() {
            let mut step = Self {
                mask: EDITED | GENERATED | u8::from(velocity != 0),
                ..Self::EMPTY
            };
            step.notes[0] = packed.0;
            return step;
        }
        let mut step = Self {
            mask: EDITED,
            ..Self::EMPTY
        };
        for &voice in part.pads() {
            let bit = 1 << voice as usize;
            step.mask |= bit; // An absent hit also replaces its factory drum.
            if value & bit != 0 {
                step.notes[voice as usize] =
                    u16::from_le_bytes([crate::instrument::drum_note(voice), velocity]);
            }
        }
        step
    }

    /// Recover the two-byte generator representation when every detail round-trips.
    pub(super) fn packed(self, part: Part) -> Option<Packed> {
        if !part.is_kit() {
            return (self.mask & GENERATED != 0).then_some(Packed(self.notes[0]));
        }
        let mut hits = 0_u8;
        let mut velocity = 0;
        let mut replaced = EDITED;
        for &voice in part.pads() {
            let bit = 1 << voice as usize;
            replaced |= bit;
            let [pitch, strength] = self.notes[voice as usize].to_le_bytes();
            if strength != 0 {
                if pitch != crate::instrument::drum_note(voice)
                    || (velocity != 0 && velocity != strength)
                {
                    return None;
                }
                hits |= bit;
                velocity = strength;
            } else if pitch != 0 {
                return None;
            }
        }
        (self.mask == replaced).then_some(Packed(u16::from_le_bytes([hits, velocity])))
    }

    pub(crate) fn slide(self) -> Option<bool> {
        (self.mask & GENERATED != 0).then_some(self.notes[0] & 0x8000 != 0)
    }

    pub(crate) fn tied(self) -> bool {
        self.mask & GENERATED != 0 && self.notes[0] & 0x80 != 0
    }

    pub(crate) fn edited(self) -> bool {
        self.mask != 0
    }

    pub(crate) fn replaces(self, part: Part, number: u8) -> bool {
        self.edited()
            && (!part.is_kit()
                || part
                    .drum(number)
                    .is_some_and(|v| self.mask & (1 << v as usize) != 0))
    }

    pub(crate) fn notes(&self) -> impl Iterator<Item = Note> + '_ {
        self.notes.iter().enumerate().filter_map(|(i, packed)| {
            let [number, velocity] = packed.to_le_bytes();
            let (number, velocity) = (number & 127, velocity & 127);
            (self.mask & (1 << i) != 0 && velocity != 0).then_some(Note { number, velocity })
        })
    }

    pub(crate) fn events(&self, phase: u16) -> impl Iterator<Item = MidiMessage> + '_ {
        let count = if self.edited() && (phase == 0 || (phase == GATE && !self.tied())) {
            VOICES
        } else {
            0
        };
        self.notes().take(count).map(move |note| {
            if phase == 0 {
                MidiMessage::On(note)
            } else {
                MidiMessage::Off(note.number)
            }
        })
    }
}

/// Pair releases with the factory strikes they belong to, even across a step boundary.
#[derive(Clone, Copy, Default)]
pub(crate) struct Suppressed([u32; 4]);

impl Suppressed {
    pub(crate) const EMPTY: Self = Self([0; 4]);

    pub(crate) fn cut(&mut self, pitch: u8) {
        self.0[usize::from(pitch / 32)] |= 1 << (pitch % 32);
    }

    pub(crate) fn factory(&mut self, step: Step, part: Part, msg: MidiMessage, phase: u16) -> bool {
        match msg {
            MidiMessage::On(n) if step.replaces(part, n.number) => {
                self.cut(n.number);
                false
            }
            MidiMessage::Off(n) => {
                let word = &mut self.0[usize::from(n / 32)];
                let bit = 1 << (n % 32);
                let pass = *word & bit == 0;
                *word &= !bit;
                pass && !(phase > 0
                    && (phase <= GATE || step.tied())
                    && step.edited()
                    && step.notes().any(|note| note.number == n))
            }
            _ => true,
        }
    }
}

struct Cell {
    // Zero inherits the factory events. EDITED alone is a melodic rest.
    mask: AtomicU8,
    notes: [AtomicU16; VOICES],
}

impl Cell {
    const fn new() -> Self {
        Self {
            mask: AtomicU8::new(0),
            notes: [const { AtomicU16::new(0) }; VOICES],
        }
    }

    fn read(&self) -> Step {
        Step {
            mask: self.mask.load(Ordering::Acquire),
            notes: core::array::from_fn(|i| self.notes[i].load(Ordering::Relaxed)),
        }
    }

    fn install(&self, step: Step) {
        for (to, value) in self.notes.iter().zip(step.notes) {
            to.store(value, Ordering::Relaxed);
        }
        self.mask.store(step.mask, Ordering::Release);
    }

    fn set_generated(&self, part: Part, packed: Packed) {
        let step = Step::generated(part, packed);
        if part.is_kit() {
            for (cell, note) in self.notes.iter().zip(step.notes) {
                cell.store(note, Ordering::Relaxed);
            }
        } else {
            self.notes[0].store(step.notes[0], Ordering::Relaxed);
        }
        self.mask.store(step.mask, Ordering::Release);
    }

    fn write(&self, part: Part, note: Note, erase: bool) -> bool {
        if erase && !part.is_kit() {
            self.mask.store(EDITED, Ordering::Release);
            return true;
        }
        let old = self.read();
        let voice = if part.is_kit() {
            let Some(voice) = part.drum(note.number) else {
                return false;
            };
            voice as usize
        } else if part.is_polyphonic() {
            let i = (0..4).find(|&i| {
                old.mask & (1 << i) == 0 || old.notes[i].to_le_bytes()[0] & 127 == note.number
            });
            let Some(i) = i else { return false };
            i
        } else {
            0
        };
        let velocity = if erase { 0 } else { note.velocity };
        self.notes[voice].store(
            u16::from_le_bytes([note.number, velocity]),
            Ordering::Relaxed,
        );
        self.mask.store(
            (old.mask & !GENERATED) | EDITED | (1 << voice),
            Ordering::Release,
        );
        true
    }
}

struct Bar {
    id: AtomicU16,
    steps: [Cell; 16],
}

/// One panel writer, with independent audio and display readers in coherent SRAM.
/// A step is latched at its onset. The audio worker never waits on the panel.
pub(crate) struct Edits {
    saved: Option<&'static super::bank::SavedSteps>,
    bars: [Bar; BARS],
    pub(super) preview: Preview,
}

#[cfg_attr(target_os = "none", unsafe(link_section = ".wavegraph.patterns"))]
pub(super) static SAVED: super::bank::SavedSteps = super::bank::SavedSteps::new();
#[cfg(not(target_os = "none"))]
pub(crate) static EDITS: Edits = Edits::with_saved(&SAVED);
#[cfg(target_os = "none")]
pub(crate) static EDITS: LiveEdits = LiveEdits;
#[cfg(target_os = "none")]
pub(crate) struct LiveEdits;
#[cfg(target_os = "none")]
static LIVE: core::sync::atomic::AtomicPtr<Edits> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

#[cfg(target_os = "none")]
pub(super) fn init_live() {
    use core::mem::MaybeUninit;
    static TAKEN: static_cell::StaticCell<()> = static_cell::StaticCell::new();
    #[unsafe(link_section = ".wavegraph.patterns")]
    static mut POOL: MaybeUninit<Edits> = MaybeUninit::uninit();
    TAKEN.init(());
    let ptr = (&raw mut POOL).cast::<Edits>();
    // SAFETY: initialize once during CPU0 boot, before publishing to any reader.
    unsafe {
        ptr.write(Edits::with_saved(&SAVED));
    }
    LIVE.store(ptr, Ordering::Release);
}

#[cfg(target_os = "none")]
impl core::ops::Deref for LiveEdits {
    type Target = Edits;
    fn deref(&self) -> &Edits {
        let ptr = LIVE.load(Ordering::Acquire);
        assert!(!ptr.is_null(), "SEQ initialized");
        // SAFETY: init_live publishes one permanent pool with atomic interior state.
        unsafe { &*ptr }
    }
}

impl Edits {
    pub(crate) const fn new() -> Self {
        Self {
            saved: None,
            preview: Preview::new(),
            bars: [const {
                Bar {
                    id: AtomicU16::new(0),
                    steps: [const { Cell::new() }; 16],
                }
            }; BARS],
        }
    }

    fn find(&self, id: u16) -> Option<&Bar> {
        self.bars
            .iter()
            .find(|bar| bar.id.load(Ordering::Acquire) == id)
    }

    pub(crate) fn step(&self, at: Address) -> Step {
        if let Some(packed) = self.preview.get(at) {
            return Step::generated(at.part, packed);
        }
        self.committed_step(at)
    }

    pub(super) fn has_bar(&self, at: Address) -> bool {
        self.find(at.bar_id()).is_some() || self.saved.is_some_and(|saved| saved.has_bar(at))
    }

    pub(super) fn committed_step(&self, at: Address) -> Step {
        let id = at.bar_id();
        if let Some(bar) = self.find(id) {
            let step = bar.steps[usize::from(at.step)].read();
            if step.edited() && bar.id.load(Ordering::Acquire) == id {
                return step;
            }
        }
        self.saved.map_or(Step::EMPTY, |saved| saved.step(at))
    }

    pub(crate) fn has_changes(&self) -> bool {
        self.bars
            .iter()
            .any(|bar| bar.id.load(Ordering::Acquire) != 0)
    }

    pub(super) fn saved(&self) {
        for bar in &self.bars {
            if bar.id.swap(0, Ordering::AcqRel) != 0 {
                for step in &bar.steps {
                    step.mask.store(0, Ordering::Release);
                }
            }
        }
    }

    pub(crate) fn write(&self, at: Address, note: Note, erase: bool) -> bool {
        let id = at.bar_id();
        let Some(bar) = self.find(id).or_else(|| self.find(0)) else {
            return false;
        };
        let cell = &bar.steps[usize::from(at.step)];
        let inherited = !cell.read().edited();
        if inherited && let Some(saved) = self.saved {
            cell.install(saved.step(at));
        }
        let ok = cell.write(at.part, note, erase);
        if ok {
            bar.id.store(id, Ordering::Release);
        } else if inherited {
            cell.mask.store(0, Ordering::Release);
        }
        ok
    }

    pub(super) const fn with_saved(saved: &'static super::bank::SavedSteps) -> Self {
        Self {
            saved: Some(saved),
            ..Self::new()
        }
    }

    pub(crate) fn cancel_preview(&self) {
        self.preview.clear();
    }

    /// The published preview remains audible until every bar is installed. A full pool
    /// leaves both the previous edits and the audition intact.
    pub(crate) fn keep(&self, at: Address, bars: u8) -> bool {
        let Some(bank) = self.preview.current(at) else {
            return false;
        };
        let mut targets = [None; 4];
        let mut free = self
            .bars
            .iter()
            .filter(|b| b.id.load(Ordering::Relaxed) == 0);
        let bars = (0..bars).zip(bank.as_chunks::<16>().0);
        for ((bar, steps), target) in bars.clone().zip(&mut targets) {
            if steps
                .iter()
                .any(|s| Packed(s.load(Ordering::Relaxed)).replacement().is_some())
            {
                *target = self
                    .find(Address { bar, ..at }.bar_id())
                    .or_else(|| free.next());
                if target.is_none() {
                    return false;
                }
            }
        }
        for ((bar, steps), target) in bars.zip(targets) {
            let Some(target) = target else { continue };
            for (cell, packed) in target.steps.iter().zip(steps) {
                if let Some(note) = Packed(packed.load(Ordering::Relaxed)).replacement() {
                    cell.set_generated(at.part, note);
                }
            }
            target
                .id
                .store(Address { bar, ..at }.bar_id(), Ordering::Release);
        }
        self.preview.clear();
        true
    }

    pub(crate) fn restore(&self, at: Address) -> bool {
        if let Some(bar) = self.find(at.bar_id()) {
            let previous = bar.steps[usize::from(at.step)]
                .mask
                .swap(0, Ordering::AcqRel);
            if bar
                .steps
                .iter()
                .all(|step| step.mask.load(Ordering::Relaxed) == 0)
            {
                bar.id.store(0, Ordering::Release);
            }
            return previous != 0;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(part: Part) -> Address {
        Address {
            house_m7: false,
            channel: Channel::One,
            part,
            slot: Slot::FIRST,
            bar: 0,
            step: 15,
        }
    }

    #[test]
    fn chords_restrike_by_pitch_clear_and_restore() {
        let pool = Edits::new();
        let at = at(Part::Organ);
        let note = |number, velocity| Note { number, velocity };
        for pitch in [60, 64, 67, 71] {
            assert!(pool.write(at, note(pitch, 65), false));
        }
        assert!(!pool.write(at, note(72, 70), false));
        assert!(pool.write(at, note(64, 103), false));
        assert_eq!(pool.step(at).notes().count(), 4);
        assert!(pool.step(at).notes().any(|n| n == note(64, 103)));
        assert!(pool.write(at, note(60, 127), true));
        assert!(pool.has_changes());
        assert!(pool.step(at).edited());
        assert_eq!(pool.step(at).notes().count(), 0);
        pool.restore(at);
        assert!(!pool.step(at).edited());
        assert!(!pool.has_changes());
    }

    #[test]
    fn full_pool_keeps_existing_edits_and_restoring_a_bar_reclaims_it() {
        let pool = Edits::new();
        let note = Note {
            number: 67,
            velocity: 90,
        };
        let base = at(Part::Mono);
        for channel in Channel::ALL {
            for bar in 0..4 {
                assert!(pool.write(
                    Address {
                        house_m7: false,
                        channel,
                        bar,
                        ..base
                    },
                    note,
                    false
                ));
            }
        }
        let other = Address {
            house_m7: false,
            part: Part::Bass,
            ..base
        };
        assert!(!pool.write(other, note, false));
        assert_eq!(pool.step(base).notes().next(), Some(note));
        pool.restore(base);
        assert!(pool.write(other, note, false));
        for different in [
            base,
            Address {
                slot: Slot::KEYS[1].1,
                ..other
            },
            Address { step: 14, ..other },
        ] {
            assert!(!pool.step(different).edited());
        }
    }
}
