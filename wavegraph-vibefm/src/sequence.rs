//! Sample-clocked playback of the original 303/303/808/909 factory MIDI.
//! The control flow edits the gate mask. The audio flow latches it once per
//! sixteenth, preserving the original timing of every enabled note and CC.

use core::convert::Infallible;
use wavegraph_core::midi::MidiMessage;
use wavegraph_patterns::{Bank, Clip, SLOTS};
use wavegraph_sequencer::{
    Clock, TICKS_PER_BAR, Transport,
    clip::{self, Cursor, Playback, Position, Source, Suppressed},
};

mod page;
pub(crate) use page::PatternPage;

struct Steps<'a> {
    clip: Clip<'a>,
    muted: u64,
}

impl Source for Steps<'_> {
    type Edit = bool;

    fn event(&self, index: usize) -> Option<clip::Event> {
        let event = self.clip.events.get(index)?;
        Some(clip::Event {
            tick: event.tick(),
            message: event.message(),
        })
    }

    fn edit(&self, step: u16) -> bool {
        self.muted & (1 << step) != 0
    }
}

struct Gate<'a, F> {
    suppressed: &'a mut Suppressed,
    deliver: &'a mut F,
    channel: usize,
}

impl<F: FnMut(usize, MidiMessage)> Playback<bool> for Gate<'_, F> {
    type Error = Infallible;

    fn begin_step(&mut self, _: Position, _: &bool, _: &bool) -> Result<(), Infallible> {
        Ok(())
    }

    fn original(
        &mut self,
        _: Position,
        muted: &bool,
        message: MidiMessage,
    ) -> Result<(), Infallible> {
        if self.suppressed.permits(message, *muted, false) {
            (self.deliver)(self.channel, message);
        }
        Ok(())
    }

    fn edited(&mut self, _: Position, _: &bool) -> Result<(), Infallible> {
        Ok(())
    }
}

struct Lane {
    // Validate the compiled clips only at init, outside the audio callback.
    clips: [Clip<'static>; SLOTS],
    muted: [u64; SLOTS],
    slot: u8,
    requested: u8,
    cursor: Cursor<bool>,
    suppressed: Suppressed,
}

impl Lane {
    fn new(bank: Bank) -> Self {
        Self {
            clips: core::array::from_fn(|slot| bank.clip(slot).expect("factory slot")),
            muted: [0; SLOTS],
            slot: 0,
            requested: 0,
            cursor: Cursor::new(false),
            suppressed: Suppressed::EMPTY,
        }
    }

    fn restart(&mut self) {
        self.slot = self.requested;
        self.cursor = Cursor::new(false);
        self.suppressed = Suppressed::EMPTY;
    }
}

pub(crate) struct Sequence {
    lanes: [Lane; 4],
    clock: Clock,
    transport: Transport,
    bar_tick: u16,
    restart: bool,
}

impl Sequence {
    pub(crate) fn new(rate: u32) -> Self {
        Self {
            lanes: Bank::ACID_RACK.map(Lane::new),
            clock: Clock::new(rate, 1),
            transport: Transport::INITIAL,
            bar_tick: 0,
            restart: false,
        }
    }

    pub(crate) fn transport(&mut self, transport: Transport) {
        if !self.transport.same_run(transport) {
            self.restart = true;
            self.bar_tick = 0;
            self.clock.restart();
        }
        self.clock.set_tempo(transport.bpm);
        self.transport = transport;
    }

    pub(crate) fn select(&mut self, channel: usize, slot: u8) {
        if let Some(lane) = self.lanes.get_mut(channel)
            && usize::from(slot) < SLOTS
        {
            lane.requested = slot;
        }
    }

    pub(crate) fn set_muted_steps(&mut self, channel: usize, slot: u8, mask: u64) {
        if let Some(dest) = self
            .lanes
            .get_mut(channel)
            .and_then(|lane| lane.muted.get_mut(usize::from(slot)))
        {
            *dest = mask;
        }
    }

    pub(crate) fn position(&self, channel: usize) -> Option<(u8, u8)> {
        let lane = self.lanes.get(channel)?;
        self.transport.playing().then(|| {
            (
                lane.slot,
                u8::try_from(lane.cursor.step()).expect("four-bar clip"),
            )
        })
    }

    pub(crate) fn tick(&mut self, mut deliver: impl FnMut(usize, MidiMessage)) {
        let reset = core::mem::take(&mut self.restart);
        let playing_tick = self.transport.playing() && self.clock.take_tick();
        if !reset && !playing_tick {
            return;
        }
        for (channel, lane) in self.lanes.iter_mut().enumerate() {
            if reset || (self.bar_tick == 0 && lane.requested != lane.slot) {
                deliver(channel, MidiMessage::Control(123, 0));
                lane.restart();
            }
            if playing_tick {
                let slot = usize::from(lane.slot);
                let steps = Steps {
                    clip: lane.clips[slot],
                    muted: lane.muted[slot],
                };
                let mut gate = Gate {
                    suppressed: &mut lane.suppressed,
                    deliver: &mut deliver,
                    channel,
                };
                if lane.cursor.tick() == steps.clip.length() {
                    let Ok(()) = lane.cursor.read(&steps, &mut gate);
                    lane.cursor.rewind();
                }
                let Ok(()) = lane.cursor.advance(&steps, &mut gate);
            }
        }
        if playing_tick {
            self.bar_tick = self.bar_tick.wrapping_add(1) % TICKS_PER_BAR;
        }
    }

    pub(crate) fn advance(&mut self, frames: usize) -> usize {
        if self.transport.playing() {
            self.clock.advance(frames)
        } else {
            frames
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate alloc;
    use super::*;
    use alloc::vec::Vec;

    /// At 3200 Hz and 120 BPM, each 32-PPQN tick spans exactly 50 frames.
    fn running() -> (Sequence, Transport) {
        let mut seq = Sequence::new(3200);
        let mut transport = Transport::new(120);
        transport.toggle();
        seq.transport(transport);
        (seq, transport)
    }

    fn collect(seq: &mut Sequence, len: usize, block: usize) -> Vec<(usize, usize, MidiMessage)> {
        let mut result = Vec::new();
        let mut frame = 0_usize;
        while frame < len {
            let end = frame.saturating_add(block).min(len);
            while frame < end {
                seq.tick(|ch, msg| result.push((frame, ch, msg)));
                let count = seq.advance(end.saturating_sub(frame));
                assert_ne!(count, 0);
                frame = frame.saturating_add(count);
            }
        }
        result
    }

    #[test]
    fn arbitrary_buffers_keep_the_factory_performance_and_boundary_releases() {
        let (mut seq, _) = running();
        let events = collect(&mut seq, 25_601, 117);
        let (mut other, _) = running();
        assert_eq!(events, collect(&mut other, 25_601, 256));
        for (channel, bank) in Bank::ACID_RACK.into_iter().enumerate() {
            let clip = bank.clip(0).expect("factory bank");
            let original: Vec<_> = clip
                .events
                .iter()
                .map(|e| (usize::from(e.tick()).saturating_mul(50), e.message()))
                .collect();
            let got: Vec<_> = events
                .iter()
                .filter(|(_, ch, _)| *ch == channel)
                .map(|(t, _, e)| (*t, *e))
                .collect();
            assert_eq!(got[0], (0, MidiMessage::Control(123, 0)));
            assert_eq!(got.get(1..=original.len()), Some(original.as_slice()));
        }
    }

    #[test]
    fn step_gates_latch_and_pending_patterns_start_together_at_the_next_bar() {
        let (mut seq, mut transport) = running();
        seq.set_muted_steps(0, 0, 1);
        let first = collect(&mut seq, 1, 1);
        assert!(
            !first
                .iter()
                .any(|(_, ch, msg)| *ch == 0 && matches!(msg, MidiMessage::On(_)))
        );
        assert!(
            first
                .iter()
                .any(|(_, ch, msg)| *ch == 0 && matches!(msg, MidiMessage::Control(74, _)))
        );
        assert!(
            first
                .iter()
                .any(|(_, ch, msg)| *ch == 3 && matches!(msg, MidiMessage::On(_)))
        );
        seq.select(0, 1);
        seq.select(3, 3);
        assert_eq!(seq.position(0), Some((0, 0)));
        let before = collect(&mut seq, 6399, 71);
        assert!(
            !before
                .iter()
                .any(|(_, _, msg)| *msg == MidiMessage::Control(123, 0))
        );
        let boundary = collect(&mut seq, 1, 1);
        let switched: Vec<_> = boundary
            .iter()
            .filter(|(_, _, msg)| *msg == MidiMessage::Control(123, 0))
            .map(|(_, ch, _)| *ch)
            .collect();
        assert_eq!(switched, [0, 3]);
        assert_eq!(seq.position(0), Some((1, 0)));
        assert_eq!(seq.position(1), Some((0, 16)));
        transport.toggle();
        seq.transport(transport);
        assert_eq!(collect(&mut seq, 512, 64).len(), 4);
        assert_eq!(seq.position(0), None);
    }
}
