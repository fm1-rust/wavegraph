//! A self-contained SEQ bank. The first 80 clips carry the original MIDI timing,
//! pitches and automation. The tail holds the current step replacements by strip,
//! instrument and slot, including rests, chords and generated ties, plus an
//! optional song in the same flash transaction.
#![allow(
    clippy::arithmetic_side_effects,
    reason = "The directory has 80 entries, each bank is under 32 KiB, and address fields are validated before indexing."
)]
use super::{
    edit::{Address, Edits, HOUSE_M7_BANK, Step},
    pattern::{BAR, Clip, SLOTS, Timed},
    song::Song,
};
use crate::{instrument::Part, panel::Channel};
pub(crate) mod transfer;
use core::sync::atomic::{AtomicU8, AtomicU16, Ordering};

const CLIPS: usize = 80;
const DIRECTORY: usize = 6 + CLIPS * 2;
pub(super) const SECTORS: usize = 5;
pub(super) const CAPACITY: usize = 4096 * SECTORS - 512;
const FACTORY_BYTES: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/patterns.bin"));
#[cfg_attr(target_os = "none", unsafe(link_section = ".wavegraph.factory"))]
#[used]
static WAVEGRAPH_FACTORY_BANK: [u8; FACTORY_BYTES.len()] =
    *include_bytes!(concat!(env!("OUT_DIR"), "/patterns.bin"));
const TAIL: usize = CAPACITY - FACTORY_BYTES.len();
const PACKED_BAR: u16 = 0x8000;
// Zero is never a bar ID. Existing banks start directly with their first edit.
const SONG_PREFIX: &[u8; 4] = b"\0\0S1";
const EDIT_BANKS: usize = Part::BANK_ORDER.len() + 1;
const BARS: usize = crate::panel::CHANNELS * EDIT_BANKS * SLOTS * 4;
const _: () = assert!(EDIT_BANKS <= 16);
const _: () = assert!(TAIL < PACKED_BAR as usize && TAIL > 0);

fn word(bytes: &[u8], at: usize) -> Option<usize> {
    Some(usize::from(u16::from_le_bytes(
        bytes.get(at..at.checked_add(2)?)?.try_into().ok()?,
    )))
}

struct ClipData<'a> {
    bars: u8,
    pitches: &'a [u8],
    events: &'a [[u8; 4]],
}

fn parse_clip(bytes: &[u8]) -> Option<ClipData<'_>> {
    let [bars @ 1..=4, count, ..] = *bytes else {
        return None;
    };
    let events = word(bytes, 2)?;
    let (pitches, data) = bytes.get(4..)?.split_at_checked(usize::from(count))?;
    let (items, rem) = data.as_chunks::<4>();
    (items.len() == events && rem.is_empty()).then_some(ClipData {
        bars,
        pitches,
        events: items,
    })
}

fn clip_bytes(base: &[u8], index: usize) -> Option<&[u8]> {
    let at = 6 + 2 * index;
    let start = word(base, at)?;
    let end = if index + 1 == CLIPS {
        base.len()
    } else {
        word(base, at + 2)?
    };
    base.get(start..end)
}

/// Validate before making any slice available to the renderer. An invalid bank
/// is left untouched; a later firmware may understand it.
fn split(bytes: &[u8]) -> Option<(&[u8], &[u8], Song)> {
    if bytes.get(..4)? != b"WGS1" || word(bytes, 6)? != DIRECTORY {
        return None;
    }
    let (base, tail) = bytes.split_at_checked(word(bytes, 4)?)?;
    if tail.len() > TAIL {
        return None;
    }
    for index in 0..CLIPS {
        let ClipData {
            bars,
            pitches,
            events,
        } = parse_clip(clip_bytes(base, index)?)?;
        let mut last = 0;
        if pitches.iter().any(|&p| p > 127) {
            return None;
        }
        for &event in events {
            let tick = Timed(event).tick();
            if !matches!(event[0] & 15, 8 | 9 | 11)
                || event[2] > 127
                || event[3] > 127
                || tick < last
                || tick > u16::from(bars) * BAR
            {
                return None;
            }
            last = tick;
        }
    }
    let (song, steps) = split_song(tail)?;
    index_bars(steps, None)?;
    Some((base, steps, song))
}

/// Skip the versioned song prefix before indexing the edit data. A reserved
/// bar ID with an unknown version or incomplete payload invalidates the bank.
fn split_song(tail: &[u8]) -> Option<(Song, &[u8])> {
    if !tail.starts_with(&[0, 0]) {
        return Some((Song::INITIAL, tail));
    }
    let record = tail.strip_prefix(SONG_PREFIX.as_slice())?;
    let (data, steps) = record.get(2..)?.split_at_checked(word(record, 0)?)?;
    Some((Song::decode(data)?, steps))
}

#[cfg(target_os = "none")]
static MOUNTED: core::sync::atomic::AtomicPtr<u8> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

fn base() -> &'static [u8] {
    #[cfg(target_os = "none")]
    {
        let ptr = MOUNTED.load(Ordering::Acquire);
        if !ptr.is_null() {
            // SAFETY: boot publishes one validated, permanently immutable CAPACITY-byte buffer.
            let storage = unsafe { core::slice::from_raw_parts(ptr, CAPACITY) };
            return &storage[..word(storage, 4).expect("mounted bank length")];
        }
    }
    #[cfg(not(target_os = "none"))]
    return &WAVEGRAPH_FACTORY_BANK;
    #[cfg(target_os = "none")]
    &[]
}

pub(super) fn clip(index: usize) -> Clip {
    #[cfg(target_os = "none")]
    {
        let clips = CLIPS_IN_RAM.load(Ordering::Acquire);
        if !clips.is_null() {
            // SAFETY: mount publishes the complete immutable directory before DSP.connect.
            return unsafe { (*clips)[index] };
        }
    }
    decode_clip(index)
}

#[cfg(target_os = "none")]
static CLIPS_IN_RAM: core::sync::atomic::AtomicPtr<[Clip; CLIPS]> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

fn decode_clip(index: usize) -> Clip {
    if base().is_empty() {
        return Clip {
            bars: 1,
            pitches: &[],
            events: &[],
        };
    }
    let ClipData {
        bars,
        pitches,
        events,
    } = parse_clip(clip_bytes(base(), index).expect("mounted clip")).expect("validated clip");
    // SAFETY: Timed is transparent over [u8; 4] with identical size and alignment.
    let events =
        unsafe { core::slice::from_raw_parts(events.as_ptr().cast::<Timed>(), events.len()) };
    Clip {
        bars,
        pitches,
        events,
    }
}

/// Decode the instrument nibble in ascending order when writing or mounting a bank.
fn bank_part(index: usize) -> Option<(Part, bool)> {
    let house_m7 = usize::from(HOUSE_M7_BANK);
    if index == house_m7 {
        return Some((Part::Sampler, true));
    }
    let part = *Part::BANK_ORDER.get(index - usize::from(index > house_m7))?;
    Some((part, false))
}

fn address(id: u16) -> Option<Address> {
    let channel = *Channel::ALL.get(usize::from(id >> 12))?;
    let (part, house_m7) = bank_part(usize::from((id >> 8) & 15))?;
    let slot = super::pattern::Slot::KEYS
        .get(usize::from(((id >> 4) & 15).checked_sub(1)?))?
        .1;
    let bar = u8::try_from(id & 15).ok().filter(|&bar| bar < 4)?;
    Some(Address {
        house_m7,
        channel,
        part,
        slot,
        bar,
        step: 0,
    })
}

fn bar_index(at: Address) -> usize {
    ((at.channel.index() * EDIT_BANKS + usize::from(at.bank_part())) * SLOTS
        + usize::from(at.slot.number() - 1))
        * 4
        + usize::from(at.bar)
}

struct Input<F> {
    read: F,
    pos: usize,
}
impl<F: Fn(usize) -> Option<u8>> Input<F> {
    fn byte(&mut self) -> Option<u8> {
        let value = (self.read)(self.pos)?;
        self.pos += 1;
        Some(value)
    }
    fn word(&mut self) -> Option<u16> {
        Some(u16::from_le_bytes([self.byte()?, self.byte()?]))
    }
    fn step(&mut self, part: Part) -> Option<Step> {
        let mask = self.byte()?;
        if mask & 0x80 == 0 {
            return None;
        }
        let voices = mask & 63;
        let stored = if part.is_kit() { self.byte()? } else { voices };
        if stored & !voices != 0 {
            return None;
        }
        let mut notes = [0; 6];
        for (i, note) in notes.iter_mut().enumerate() {
            if stored & (1 << i) != 0 {
                *note = self.word()?;
            }
        }
        Some(Step { mask, notes })
    }
}

// Mount, inbound validation and installation share one parser in flash.
#[inline(never)]
fn index_bars(bytes: &[u8], offsets: Option<&[AtomicU16; BARS]>) -> Option<()> {
    let mut input = Input {
        read: |i| bytes.get(i).copied(),
        pos: 0,
    };
    let mut prev = 0;
    while input.pos < bytes.len() {
        let tag = input.word()?;
        let id = tag & !PACKED_BAR;
        if id <= prev {
            return None;
        }
        prev = id;
        let at = address(id)?;
        let offset = u16::try_from(input.pos).ok()?;
        if tag & PACKED_BAR != 0 {
            bytes.get(input.pos..input.pos.checked_add(32)?)?;
            input.pos += 32;
        } else {
            let mask = input.word()?;
            if mask == 0 {
                return None;
            }
            for _ in 0..mask.count_ones() {
                input.step(at.part)?;
            }
        }
        if let Some(offsets) = offsets {
            offsets[bar_index(at)].store(offset | (tag & PACKED_BAR), Ordering::Release);
        }
    }
    Some(())
}

/// Lookup table for the last committed steps. The panel owns unsaved edits.
/// Installation happens with transport stopped and DMA muted. Atomic bytes also
/// keep a display or retiring worker read safe across the publication boundary.
pub(super) struct SavedSteps {
    offsets: [AtomicU16; BARS],
    bytes: [AtomicU8; TAIL],
}
impl SavedSteps {
    pub(super) const fn new() -> Self {
        Self {
            offsets: [const { AtomicU16::new(0) }; BARS],
            bytes: [const { AtomicU8::new(0) }; TAIL],
        }
    }
    pub(super) fn install(&self, bytes: &[u8]) {
        for offset in &self.offsets {
            offset.store(0, Ordering::Release);
        }
        for (to, &byte) in self.bytes.iter().zip(bytes) {
            to.store(byte, Ordering::Relaxed);
        }
        index_bars(bytes, Some(&self.offsets)).expect("validated steps");
    }
    pub(super) fn has_bar(&self, at: Address) -> bool {
        self.offsets[bar_index(at)].load(Ordering::Acquire) != 0
    }
    pub(super) fn step(&self, at: Address) -> Step {
        if at.bar >= 4 || at.step >= 16 {
            return Step::EMPTY;
        }
        let offset = self.offsets[bar_index(at)].load(Ordering::Acquire);
        if offset == 0 {
            return Step::EMPTY;
        }
        let mut input = Input {
            pos: usize::from(offset & !PACKED_BAR),
            read: |i: usize| self.bytes.get(i).map(|v| v.load(Ordering::Relaxed)),
        };
        if offset & PACKED_BAR != 0 {
            input.pos += 2 * usize::from(at.step);
            return input.word().map_or(Step::EMPTY, |v| {
                Step::generated(at.part, super::generate::Packed(v))
            });
        }
        let Some(mask) = input.word() else {
            return Step::EMPTY;
        };
        let bit = 1_u16 << at.step;
        if mask & bit != 0 {
            for _ in 0..(mask & (bit - 1)).count_ones() {
                if input.step(at.part).is_none() {
                    return Step::EMPTY;
                }
            }
            return input.step(at.part).unwrap_or(Step::EMPTY);
        }
        Step::EMPTY
    }
}

struct Output<'a> {
    bytes: &'a mut [u8],
    pos: usize,
}
impl Output<'_> {
    fn push(&mut self, bytes: &[u8]) -> Option<()> {
        let end = self.pos.checked_add(bytes.len())?;
        self.bytes.get_mut(self.pos..end)?.copy_from_slice(bytes);
        self.pos = end;
        Some(())
    }
    fn step(&mut self, part: Part, step: Step) -> Option<()> {
        self.push(&[step.mask])?;
        let mut stored = step.mask & 63;
        if part.is_kit() {
            for (i, &note) in step.notes.iter().enumerate() {
                if note == 0 {
                    stored &= !(1 << i);
                }
            }
            self.push(&[stored])?;
        }
        for (i, note) in step.notes.iter().enumerate() {
            if stored & (1 << i) != 0 {
                self.push(&note.to_le_bytes())?;
            }
        }
        Some(())
    }
}

fn write_song(output: &mut Output<'_>, song: &Song) -> Option<()> {
    if *song != Song::INITIAL {
        output.push(SONG_PREFIX)?;
        let length_at = output.pos;
        output.push(&[0; 2])?;
        let length = song.encode(&mut output.bytes[output.pos..])?;
        output.bytes[length_at..length_at + 2]
            .copy_from_slice(&u16::try_from(length).ok()?.to_le_bytes());
        output.pos += length;
    }
    Some(())
}

fn encode(edits: &Edits, song: &Song, buffer: &mut [u8]) -> Option<usize> {
    let mut output = Output {
        bytes: buffer,
        pos: 0,
    };
    output.push(base())?;
    let start = output.pos;
    write_song(&mut output, song)?;
    for channel in Channel::ALL {
        // Stable numeric order for the serialized bar identities.
        for (part, house_m7) in (0..EDIT_BANKS).filter_map(bank_part) {
            for (_, slot) in super::pattern::Slot::KEYS {
                for bar in 0..slot.factory_clip(part, channel, house_m7).bars {
                    let at = Address {
                        house_m7,
                        channel,
                        part,
                        slot,
                        bar,
                        step: 0,
                    };
                    if !edits.has_bar(at) {
                        continue;
                    }
                    let mut packed = [0_u16; 16];
                    let compact = (0..16).zip(&mut packed).all(|(step, word)| {
                        edits
                            .committed_step(Address { step, ..at })
                            .packed(at.part)
                            .is_some_and(|p| {
                                *word = p.0;
                                true
                            })
                    });
                    if compact {
                        output.push(&(at.bar_id() | PACKED_BAR).to_le_bytes())?;
                        for word in packed {
                            output.push(&word.to_le_bytes())?;
                        }
                        continue;
                    }
                    let header = output.pos;
                    output.push(&at.bar_id().to_le_bytes())?;
                    output.push(&[0; 2])?;
                    let mut mask = 0_u16;
                    for step in 0..16 {
                        let data = edits.committed_step(Address { step, ..at });
                        if data.edited() {
                            mask |= 1 << step;
                            output.step(part, data)?;
                        }
                    }
                    if mask == 0 {
                        output.pos = header;
                    } else {
                        output.bytes[header + 2..header + 4].copy_from_slice(&mask.to_le_bytes());
                    }
                }
            }
        }
    }
    (output.pos - start <= TAIL).then_some(output.pos)
}

#[cfg(target_os = "none")]
pub(crate) mod flash {
    use super::*;
    use crate::sequencer::{
        edit::{EDITS, SAVED},
        save::SaveStatus,
    };
    use core::mem::MaybeUninit;
    use fm1_rticx::bsp::storage::{Error, StoragePort};
    use static_cell::StaticCell;
    use transfer::{Import, Transfer};
    use wavegraph_remote::bank::{self, Failure, Record, fingerprint};

    fn retry_busy<T>(mut attempt: impl FnMut() -> Result<T, Error>) -> Result<T, Error> {
        match attempt() {
            Err(Error::Busy) => attempt(),
            result => result,
        }
    }

    pub struct Writer {
        mounted: bool,
        work: &'static mut [u8; CAPACITY],
        transfer: Transfer,
        seed: u32,
        saved_song: Song,
        steps_len: usize,
    }

    pub(crate) fn mount(port: &mut StoragePort) -> (Writer, Song) {
        static TAKEN: StaticCell<()> = StaticCell::new();
        #[unsafe(link_section = ".wavegraph.patterns")]
        static mut RAM: MaybeUninit<[[u8; CAPACITY]; 2]> = MaybeUninit::uninit();
        TAKEN.init(());
        let ptr = (&raw mut RAM).cast::<[[u8; CAPACITY]; 2]>();
        // SAFETY: the XIP app owns the loader's two scratch slots until reset.
        // This is the sole borrow. Boot initializes both buffers before sharing.
        let [initial, work] = unsafe {
            ptr.write_bytes(0, 1);
            &mut *ptr
        };
        SAVED.install(&[]);
        let song = (|| {
            // SAFETY: the app links fm1-storage.x, both CPU1 loops checkpoint, and
            // CPU0 owns SPI0. The audio, display and USB DMA buffers are in SRAM.
            let len = retry_busy(|| {
                let mut store = unsafe { port.open(*b"WGSE") }?;
                if store.slot_count() != 1 || store.max_len() != CAPACITY {
                    return Err(Error::OutOfRange);
                }
                store.load(0, initial)
            })
            .ok()??;
            let (_, steps, song) = split(&initial[..len])?;
            SAVED.install(steps);
            let steps_len = steps.len();
            MOUNTED.store(initial.as_mut_ptr(), Ordering::Release);
            Some((song, steps_len))
        })();
        let mounted = song.is_some();
        if !mounted {
            // Raw-image emulators have an XIP window but can lack the raw NOR
            // controller. Copy only the build's exact factory seed, before any
            // renderer or DMA starts. A failed probe never enables flash writes.
            unsafe extern "C" {
                static __wavegraph_seed_xip: [u8; SECTORS * 8192 - 256];
            }
            let first = (&raw const __wavegraph_seed_xip).cast::<u8>();
            const FACTORY_HASH: u32 = fingerprint(FACTORY_BYTES);
            for offset in [0, SECTORS * 4096] {
                let dst = &mut initial[..FACTORY_BYTES.len()];
                // SAFETY: both linker-reserved copies are inside the 1 MiB XIP window.
                // At boot no agent modifies them, and dst is disjoint initialized SRAM.
                unsafe {
                    core::ptr::copy_nonoverlapping(
                        first.wrapping_add(offset),
                        dst.as_mut_ptr(),
                        dst.len(),
                    );
                }
                if fingerprint(dst) == FACTORY_HASH && split(dst).is_some() {
                    MOUNTED.store(initial.as_mut_ptr(), Ordering::Release);
                    break;
                }
            }
        }
        super::super::edit::init_live();
        #[unsafe(link_section = ".wavegraph.patterns")]
        static mut CLIP_RAM: MaybeUninit<[Clip; CLIPS]> = MaybeUninit::uninit();
        let table = (&raw mut CLIP_RAM).cast::<[Clip; CLIPS]>();
        for i in 0..CLIPS {
            // SAFETY: TAKEN grants exclusive initialization of each directory entry.
            unsafe {
                table.cast::<Clip>().add(i).write(decode_clip(i));
            }
        }
        CLIPS_IN_RAM.store(table, Ordering::Release);
        let (song, steps_len) = song.unwrap_or((Song::INITIAL, 0));
        (
            Writer {
                mounted,
                work,
                transfer: Transfer::Idle,
                seed: fingerprint(base()),
                saved_song: song,
                steps_len,
            },
            song,
        )
    }

    impl Writer {
        pub(crate) fn disconnect(&mut self) {
            self.transfer = Transfer::Idle;
        }

        #[inline(never)]
        pub(crate) fn reply(
            &mut self,
            id: u32,
            record: Record<'_>,
            import: &mut Import,
            out: &mut [u8],
        ) -> usize {
            let start = base().len();
            let tail = &mut self.work[start..CAPACITY.min(start + TAIL)];
            let reply = if !self.mounted {
                Record::Error(Failure::Storage)
            } else if record == Record::Open && !import.busy() {
                let mut output = Output {
                    bytes: tail,
                    pos: 0,
                };
                write_song(&mut output, &self.saved_song).expect("mounted song fits");
                let end = output.pos + self.steps_len;
                for (to, from) in output.bytes[output.pos..end].iter_mut().zip(&SAVED.bytes) {
                    *to = from.load(Ordering::Relaxed);
                }
                self.transfer.open(id, self.seed, &output.bytes[..end])
            } else {
                self.transfer.handle(id, record, tail, import)
            };
            bank::encode(id, reply, out).unwrap_or(0)
        }

        pub(crate) fn available(&self) -> bool {
            self.mounted
        }

        pub(crate) fn save(&mut self, port: &mut StoragePort, song: &Song) -> SaveStatus {
            self.disconnect();
            if !self.mounted {
                return SaveStatus::Unavailable;
            }
            let Some(len) = encode(&EDITS, song, self.work) else {
                return SaveStatus::Full;
            };
            self.persist(port, len)
        }

        pub(crate) fn import(&mut self, port: &mut StoragePort, id: u32) -> (SaveStatus, Song) {
            let Transfer::Ready { id: staged, len } = core::mem::take(&mut self.transfer) else {
                return (SaveStatus::Failed, self.saved_song);
            };
            if id != staged {
                return (SaveStatus::Failed, self.saved_song);
            }
            let base = base();
            self.work[..base.len()].copy_from_slice(base);
            let status = self.persist(port, base.len() + usize::from(len));
            (status, self.saved_song)
        }

        fn persist(&mut self, port: &mut StoragePort, len: usize) -> SaveStatus {
            // SAFETY: same system-wide ownership as mount. Audio has published
            // two silent DMA halves and stopped submitting worker jobs.
            let result = retry_busy(|| {
                let mut store = unsafe { port.open(*b"WGSE") }?;
                let bytes = &self.work[..len];
                match store.save(0, bytes) {
                    // Power loss can tear the ownership tag of the inactive copy.
                    // Mount already validated a complete bank in this exclusive
                    // partition. Reclaim preserves that bank while clearing its peer.
                    Err(Error::Occupied) => {
                        store.reclaim(0)?;
                        store.save(0, bytes)
                    }
                    result => result,
                }
            });
            if result.is_err() {
                return SaveStatus::Failed;
            }
            let (song, steps) = split_song(&self.work[base().len()..len]).expect("validated song");
            SAVED.install(steps);
            EDITS.saved();
            self.steps_len = steps.len();
            self.saved_song = song;
            SaveStatus::Saved
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sequencer::generate::{Options, Roll};
    use wavegraph_dsp::midi::Note;

    fn commit(pool: &Edits, saved: &SavedSteps, bytes: &mut [u8]) -> usize {
        let len = encode(pool, &Song::INITIAL, bytes).expect("fits the bank");
        let (base, tail, song) = split(&bytes[..len]).expect("valid complete record");
        assert_eq!(base, &WAVEGRAPH_FACTORY_BANK);
        assert_eq!(song, Song::INITIAL);
        saved.install(tail);
        pool.saved();
        len
    }

    #[test]
    fn old_house_chord_edits_and_polysynth_edits_keep_distinct_bank_ids() {
        // Slot 1 on channel 1. Existing records use bank 10 for the sampler's
        // House m7 clips, even though Polysynth is now instrument 10.
        for (id, part, house_m7) in [
            (0x0a10, Part::Sampler, true),
            (0x0b10, Part::Polysynth, false),
        ] {
            let at = address(id).expect("valid bank ID");
            assert_eq!((at.part, at.house_m7), (part, house_m7));
            assert_eq!(at.bar_id(), id);
        }
    }

    #[test]
    fn scenes_share_the_bank_with_legacy_edits_and_validate_before_mount() {
        let saved = Box::leak(Box::new(SavedSteps::new()));
        let pool = Edits::with_saved(saved);
        let at = Address {
            house_m7: false,
            channel: Channel::Four,
            part: Part::Organ,
            slot: super::super::pattern::Slot::FIRST,
            bar: 0,
            step: 15,
        };
        let note = Note {
            number: 61,
            velocity: 110,
        };
        assert!(pool.write(at, note, false));
        let mut buffer = vec![0; CAPACITY];
        let legacy = commit(&pool, saved, &mut buffer);
        let old_edits = buffer[base().len()..legacy].to_vec();

        let mut song = Song::INITIAL;
        song.scenes[3] = song.scenes[1];
        song.take.initial = song.scenes[2];
        song.take.bars = 5;
        song.take.set_launch(4, Some(3));
        let length = encode(&pool, &song, &mut buffer).expect("room for song and edits");
        let (_, steps, restored) = split(&buffer[..length]).expect("cold mount");
        assert_eq!(restored, song);
        assert_eq!(steps, &old_edits);
        saved.install(steps);
        assert_eq!(saved.step(at).notes().collect::<Vec<_>>(), [note]);
        assert!(encode(&pool, &song, &mut buffer[..length - 1]).is_none());
        assert_eq!(saved.step(at).notes().count(), 1);

        let tail = base().len();
        let prefix_length = 6;
        assert!(split(&buffer[..tail + prefix_length]).is_none());
        buffer[tail + 3] = b'2';
        assert!(split(&buffer[..length]).is_none());
        buffer[tail + 3] = b'1';
        buffer[tail + 4..tail + prefix_length].fill(0xff);
        assert!(split(&buffer[..length]).is_none());
    }

    #[test]
    fn replace_every_instrument_slot_across_saves_and_cold_mount() {
        let saved = Box::leak(Box::new(SavedSteps::new()));
        let pool = Edits::with_saved(saved);
        let mut bytes = vec![0; CAPACITY];
        let mut expected = Vec::new();
        let mut len = 0;
        for (part, channel, house_m7) in Part::BANK_ORDER
            .into_iter()
            .map(|part| (part, Channel::One, false))
            .chain([
                (Part::Bass, Channel::Two, false),
                (Part::Sampler, Channel::One, true),
            ])
        {
            for (_, slot) in super::super::pattern::Slot::KEYS {
                let at = Address {
                    house_m7,
                    part,
                    channel,
                    slot,
                    bar: 0,
                    step: 0,
                };
                let clip = slot.factory_clip(part, channel, house_m7);
                let mut roll = Roll::new(Options::INITIAL, u32::from(at.bar_id()), at, clip, &pool);
                while !roll.advance(&pool) {}
                assert!(pool.keep(at, clip.bars));
                for bar in 0..clip.bars {
                    for step in 0..16 {
                        let address = Address { bar, step, ..at };
                        let data = pool.step(address);
                        expected.push((
                            address,
                            data.mask,
                            data.notes().collect::<Vec<_>>(),
                            data.slide(),
                            data.tied(),
                        ));
                    }
                }
                len = commit(&pool, saved, &mut bytes);
            }
        }
        let cold = Box::leak(Box::new(SavedSteps::new()));
        cold.install(split(&bytes[..len]).expect("last save").1);
        let after = Edits::with_saved(cold);
        for (at, mask, notes, slide, tied) in expected {
            let data = after.step(at);
            assert_eq!(
                (
                    data.mask,
                    data.notes().collect::<Vec<_>>(),
                    data.slide(),
                    data.tied()
                ),
                (mask, notes, slide, tied)
            );
        }
        let other_strip = Address {
            house_m7: false,
            part: Part::Bass,
            channel: Channel::Three,
            slot: super::super::pattern::Slot::FIRST,
            bar: 0,
            step: 0,
        };
        assert!(!after.step(other_strip).edited());
    }

    #[test]
    fn unsaved_changes_and_previews_do_not_modify_the_committed_bank() {
        let saved = Box::leak(Box::new(SavedSteps::new()));
        let pool = Edits::with_saved(saved);
        let at = Address {
            house_m7: false,
            channel: Channel::Three,
            part: Part::Organ,
            slot: super::super::pattern::Slot::FIRST,
            bar: 0,
            step: 7,
        };
        let mut bytes = vec![0; CAPACITY];
        for number in [60, 64, 67] {
            assert!(pool.write(
                at,
                Note {
                    number,
                    velocity: 105
                },
                false
            ));
        }
        let len = commit(&pool, saved, &mut bytes);
        let first = bytes[..len].to_vec();
        assert!(pool.write(
            at,
            Note {
                number: 71,
                velocity: 90
            },
            false
        ));
        assert_eq!(saved.step(at).notes().count(), 3);
        assert_eq!(pool.step(at).notes().count(), 4);
        assert!(encode(&pool, &Song::INITIAL, &mut [0; DIRECTORY]).is_none());
        assert_eq!(saved.step(at).notes().count(), 3);
        assert!(pool.restore(at));
        let mut roll = Roll::new(
            Options::INITIAL,
            9,
            at,
            at.slot.clip(at.part, at.channel),
            &pool,
        );
        while !roll.advance(&pool) {}
        let len = encode(&pool, &Song::INITIAL, &mut bytes).expect("explicit save");
        assert_eq!(&bytes[..len], first);
        assert!(split(&bytes[..len - 1]).is_none());
        bytes[6] ^= 1;
        assert!(split(&bytes[..len]).is_none());
    }
}
