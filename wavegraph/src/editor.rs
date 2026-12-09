//! Live pattern editing and output monitoring for an in-process instrument.
use crate::{
    Control, MidiCommand, Note, Pattern, Step, Waveform, scope,
    telemetry::{Measurements, SignalTap, TapBlock},
};
use std::io;
use tokio::sync::watch;
use wavegraph_audio::Block;
use wavegraph_compiler::Node;

/// Sounding slot and position of one bank in the last submitted audio block.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SlotPlayback {
    /// Zero-based bank slot.
    pub slot: u8,
    /// Zero-based sixteenth within the sounding clip.
    pub step: u8,
}

/// Meters and transport position from the most recently submitted PCM block.
/// Device buffering can place this ahead of the loudspeakers.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Playback {
    /// Zero-based sixteenth since the last Start. Present while the transport plays.
    pub step: Option<u64>,
    /// Held sixteenth while the editor transport is paused.
    pub paused_step: Option<u64>,
    /// Absolute left and right master peaks, normalized to full scale.
    pub peaks: [f32; 2],
    /// Four pre-fader input peaks of the first mixer4, zero without a mixer.
    pub mixer_peaks: [f32; 4],
    /// Fraction of gain removed by the first master's compressor and limiter, excluding makeup.
    pub master_reduction: f32,
    /// Entity-keyed observations of the same submitted block.
    pub measurements: Measurements,
    pub(crate) slots: [Option<(u8, SlotPlayback)>; 4],
}

impl Playback {
    /// Sounding clip and local step of a banked instrument.
    #[must_use]
    pub fn slot(&self, node: u8) -> Option<SlotPlayback> {
        self.slots
            .iter()
            .flatten()
            .find(|(id, _)| *id == node)
            .map(|&(_, pos)| pos)
    }
}

/// One complete step in a batch of bank edits.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BankStep {
    /// Native instrument node.
    pub node: u8,
    /// Zero-based slot.
    pub slot: u8,
    /// Sixteenth within the clip.
    pub index: usize,
    /// Notes sounding on this step.
    pub notes: Step,
    /// Outgoing 303 slide.
    pub slide: bool,
}

/// Slot and sequencer enable for one lane of a rack scene.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SceneLane {
    /// Native instrument node.
    pub node: u8,
    /// Zero-based slot.
    pub slot: u8,
    /// Whether the sequencer plays this lane.
    pub enabled: bool,
}

#[derive(Debug, PartialEq)]
pub(crate) enum Command {
    Effect(u8, crate::rack::Edit),
    BankSteps(Vec<BankStep>),
    Scene([SceneLane; 4]),
    Midi(MidiCommand),
    Pause(bool),
    ToggleTransport,
    Tempo(u16),
    Step {
        node: u8,
        slot: u8,
        index: usize,
        notes: Step,
    },
    Slide {
        node: u8,
        slot: u8,
        index: usize,
        slide: bool,
    },
    Select {
        node: u8,
        slot: u8,
    },
}

/// Latest submitted playback state for an event loop or another Tokio task.
/// Each subscriber has its own read position. A slow reader sees the latest
/// state and can skip intermediate blocks. Reads return owned snapshots.
#[derive(Clone, Debug)]
pub struct PlaybackUpdates(watch::Receiver<Playback>);

impl PlaybackUpdates {
    /// Copy the current state and mark it seen by this subscriber.
    #[must_use]
    pub fn current(&mut self) -> Playback {
        self.0.borrow_and_update().clone()
    }

    /// Wait for new state, or return `None` when the output has closed.
    pub async fn changed(&mut self) -> Option<Playback> {
        self.0.changed().await.ok()?;
        Some(self.current())
    }
}

#[derive(Debug)]
pub(crate) struct EditorBank {
    pub node: u8,
    pub slots: Vec<Pattern>,
    pub selected: u8,
}

/// An in-process pattern editor with metering and waveform capture.
///
/// Each session has at most one editor. Borrow it on the UI thread to draw the
/// last successfully queued edits. The DSP applies them at a block boundary.
/// When the control queue is full, edits return [`io::ErrorKind::WouldBlock`]
/// and the editor retains the previous value.
///
/// # Examples
///
/// ```rust,no_run
/// use wavegraph::{Host, OutputMode, RACK_3389};
///
/// fn main() -> std::io::Result<()> {
///     let (host, mut editor) = Host::start_with_editor(RACK_3389, 122, OutputMode::Device)?;
///     editor.set_tempo(128)?;
///     let bass = editor.patterns()[0].node;
///     editor.set_step(bass, 0, &[])?; // Rest on the first sixteenth.
///     editor.toggle_transport()?; // Start with the edited pattern.
///     host.shutdown()
/// }
/// ```
#[derive(Debug)]
pub struct Editor {
    control: Control,
    playback: watch::Receiver<Playback>,
    waveform: scope::Latest,
    waveforms: scope::Waveforms,
    patterns: Vec<Pattern>,
    banks: Vec<EditorBank>,
    tempo: u16,
    nodes: Vec<Node>,
}

impl Editor {
    pub(crate) fn new(
        control: Control,
        mut patterns: Vec<Pattern>,
        tempo: u16,
        nodes: Vec<Node>,
        mut banks: Vec<EditorBank>,
        taps: Vec<SignalTap>,
    ) -> (Self, Monitor) {
        for bank in &mut banks {
            let current = patterns
                .iter_mut()
                .find(|p| p.node == bank.node)
                .expect("bound bank");
            core::mem::swap(current, &mut bank.slots[0]);
        }
        let (state, playback) = watch::channel(Playback::default());
        let waveform = scope::Latest::default();
        let capture = scope::Capture::new(waveform.clone());
        let waveforms = scope::Waveforms::new(taps);
        let captures = waveforms.captures();
        (
            Self {
                control,
                playback,
                waveform,
                waveforms,
                patterns,
                banks,
                tempo,
                nodes,
            },
            Monitor {
                state,
                capture,
                captures,
            },
        )
    }

    /// MIDI performance commands and optional RPC for the same session.
    #[must_use]
    pub fn control(&self) -> &Control {
        &self.control
    }

    /// Queue a native effect edit for a patch alias, including while paused.
    ///
    /// # Errors
    /// Returns InvalidInput for an unknown alias or incompatible edit, WouldBlock
    /// for a full queue and BrokenPipe after shutdown.
    pub fn edit_effect(&self, alias: &str, edit: crate::rack::Edit) -> io::Result<()> {
        let node = self
            .nodes
            .iter()
            .position(|n| n.alias == alias && edit.accepts(&n.kind))
            .and_then(|i| u8::try_from(i).ok())
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "effect edit does not match node",
                )
            })?;
        self.control.enqueue(Command::Effect(node, edit))
    }

    /// Pause at the next block boundary, or resume at the same musical tick.
    /// Held sequenced notes are released. Clip cursors and automation survive
    /// the pause. Use [`Self::toggle_transport`] to start a stopped sequencer
    /// or [`MidiCommand::Play`] to restart from the beginning.
    ///
    /// # Errors
    /// Returns WouldBlock for a full command queue or BrokenPipe after shutdown.
    pub fn set_paused(&self, paused: bool) -> io::Result<()> {
        self.control.enqueue(Command::Pause(paused))
    }

    /// Start a stopped sequencer on step one, pause playback, or resume in place.
    /// The DSP resolves each toggle in order at a block boundary.
    ///
    /// # Errors
    /// Returns WouldBlock for a full command queue or BrokenPipe after shutdown.
    pub fn toggle_transport(&self) -> io::Result<()> {
        self.control.enqueue(Command::ToggleTransport)
    }

    /// Tempo in BPM, including the most recently queued tempo change.
    #[must_use]
    pub fn tempo(&self) -> u16 {
        self.tempo
    }

    /// Change the tempo at a block boundary while preserving transport phase.
    ///
    /// # Errors
    /// Returns InvalidInput outside 30–300 BPM, WouldBlock for a full queue,
    /// or BrokenPipe after shutdown.
    pub fn set_tempo(&mut self, bpm: u16) -> io::Result<()> {
        if !(30..=300).contains(&bpm) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "tempo must be between 30 and 300 BPM",
            ));
        }
        self.control.enqueue(Command::Tempo(bpm))?;
        self.tempo = bpm;
        Ok(())
    }

    /// Replace the notes at one zero-based step. An empty slice makes a rest.
    ///
    /// # Errors
    /// Returns InvalidInput for invalid addresses or notes, WouldBlock for a full
    /// queue or BrokenPipe after shutdown. An error preserves the previous step.
    pub fn set_step(&mut self, node: u8, index: usize, notes: &[Note]) -> io::Result<()> {
        self.set_slot_step(node, self.selected_slot(node).unwrap_or(0), index, notes)
    }

    /// Edit a specific slot, including a sounding slot with a launch pending.
    ///
    /// # Errors
    /// Returns the same errors as [`Self::set_step`], including for an absent slot.
    pub fn set_slot_step(
        &mut self,
        node: u8,
        slot: u8,
        index: usize,
        notes: &[Note],
    ) -> io::Result<()> {
        let pattern = self.slot_pattern(node, slot).ok_or_else(unknown_slot)?;
        let notes = Step::from_slice(notes)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "too many notes"))?;
        pattern.validate(index, &notes)?;
        self.control.enqueue(Command::Step {
            node,
            slot,
            index,
            notes: notes.clone(),
        })?;
        self.slot_pattern_mut(node, slot).steps[index] = notes;
        Ok(())
    }

    /// Set the outgoing slide into the following step when both contain notes.
    ///
    /// # Errors
    /// Returns InvalidInput for a non-bass node or absent step, WouldBlock
    /// for a full queue, or BrokenPipe after shutdown.
    pub fn set_slide(&mut self, node: u8, index: usize, slide: bool) -> io::Result<()> {
        self.set_slot_slide(node, self.selected_slot(node).unwrap_or(0), index, slide)
    }

    /// Edit an outgoing slide in a specific bank slot.
    ///
    /// # Errors
    /// Returns the same errors as [`Self::set_slide`], including for an absent slot.
    pub fn set_slot_slide(
        &mut self,
        node: u8,
        slot: u8,
        index: usize,
        slide: bool,
    ) -> io::Result<()> {
        self.slot_pattern(node, slot)
            .filter(|p| p.kind == "tb303" && index < p.steps.len())
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "unknown bass step"))?;
        self.control.enqueue(Command::Slide {
            node,
            slot,
            index,
            slide,
        })?;
        self.slot_pattern_mut(node, slot).slide[index] = slide;
        Ok(())
    }

    /// Request the zero-based slot for the next bar, or select it immediately while stopped.
    /// The last request wins. Selecting the sounding slot cancels a pending launch.
    ///
    /// # Errors
    /// Returns InvalidInput for an absent bank or slot, WouldBlock for a full queue,
    /// or BrokenPipe after shutdown. A failed send preserves the previous selection.
    pub fn select_slot(&mut self, node: u8, slot: u8) -> io::Result<()> {
        self.check_bank(node, slot)?;
        if self.selected_slot(node) != Some(slot) {
            self.control.enqueue(Command::Select { node, slot })?;
            self.show_slot(node, slot);
        }
        Ok(())
    }

    fn check_bank(&self, node: u8, slot: u8) -> io::Result<()> {
        self.banks
            .iter()
            .any(|b| b.node == node && usize::from(slot) < b.slots.len())
            .then_some(())
            .ok_or_else(unknown_slot)
    }

    fn show_slot(&mut self, node: u8, slot: u8) {
        let bank = self
            .banks
            .iter_mut()
            .find(|b| b.node == node)
            .expect("validated bank");
        if bank.selected != slot {
            let live = self
                .patterns
                .iter_mut()
                .find(|p| p.node == node)
                .expect("validated pattern");
            core::mem::swap(live, &mut bank.slots[usize::from(bank.selected)]);
            core::mem::swap(live, &mut bank.slots[usize::from(slot)]);
            bank.selected = slot;
        }
    }

    /// Apply a complete bank import at one audio block boundary.
    ///
    /// # Errors
    /// Invalid slots, steps, pitches, slides or a full queue leave every lane intact.
    pub fn apply_bank_steps(&mut self, edits: Vec<BankStep>) -> io::Result<()> {
        for edit in &edits {
            self.check_bank(edit.node, edit.slot)?;
            let pattern = self
                .slot_pattern(edit.node, edit.slot)
                .ok_or_else(unknown_slot)?;
            pattern.validate(edit.index, &edit.notes)?;
            if edit.slide && pattern.kind != "tb303" {
                return Err(unknown_slot());
            }
        }
        if !edits.is_empty() {
            self.control.enqueue(Command::BankSteps(edits.clone()))?;
            for edit in edits {
                let pattern = self.slot_pattern_mut(edit.node, edit.slot);
                pattern.steps[edit.index] = edit.notes;
                pattern.slide[edit.index] = edit.slide;
            }
        }
        Ok(())
    }

    /// Launch all four scene lanes together at the next bar, or immediately when stopped.
    ///
    /// # Errors
    /// Rejects unknown slots, duplicate instruments and a full control queue atomically.
    pub fn launch_scene(&mut self, lanes: [SceneLane; 4]) -> io::Result<()> {
        for (i, lane) in lanes.iter().enumerate() {
            self.check_bank(lane.node, lane.slot)?;
            if lanes[..i].iter().any(|other| other.node == lane.node) {
                return Err(unknown_slot());
            }
        }
        self.control.enqueue(Command::Scene(lanes))?;
        for lane in lanes {
            self.show_slot(lane.node, lane.slot);
        }
        Ok(())
    }

    /// The most recently requested slot, including a launch waiting for the downbeat.
    #[must_use]
    pub fn selected_slot(&self, node: u8) -> Option<u8> {
        self.banks
            .iter()
            .find(|b| b.node == node)
            .map(|b| b.selected)
    }

    /// View any slot, including edits made on previous visits. An unbanked instrument has only slot zero.
    #[must_use]
    pub fn slot_pattern(&self, node: u8, slot: u8) -> Option<&Pattern> {
        if let Some(bank) = self.banks.iter().find(|b| b.node == node) {
            if bank.selected != slot {
                return bank.slots.get(usize::from(slot));
            }
        } else if slot != 0 {
            return None;
        }
        self.patterns.iter().find(|p| p.node == node)
    }

    fn slot_pattern_mut(&mut self, node: u8, slot: u8) -> &mut Pattern {
        if let Some(bank) = self
            .banks
            .iter_mut()
            .find(|b| b.node == node && b.selected != slot)
        {
            return &mut bank.slots[usize::from(slot)];
        }
        self.patterns
            .iter_mut()
            .find(|p| p.node == node)
            .expect("validated pattern")
    }

    /// Requested pattern for each instrument, including all successfully queued edits.
    #[must_use]
    pub fn patterns(&self) -> &[Pattern] {
        &self.patterns
    }

    /// A node's literal constructor option from the source patch.
    #[must_use]
    pub fn option(&self, alias: &str, key: &str) -> Option<&str> {
        self.nodes
            .iter()
            .find(|n| n.alias == alias)?
            .options
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, value)| value.as_str())
    }

    /// Snapshot of the latest submitted block. Reading never waits for another block.
    #[must_use]
    pub fn playback(&self) -> Playback {
        self.playback.borrow().clone()
    }

    /// Subscribe to changes after the current submitted playback state. Clocked
    /// silence with unchanged position and levels leaves the subscriber asleep.
    #[must_use]
    pub fn subscribe_playback(&self) -> PlaybackUpdates {
        let mut rx = self.playback.clone();
        rx.mark_unchanged();
        PlaybackUpdates(rx)
    }

    /// Copy the latest complete waveform without waiting. Returns `None`
    /// before the first sweep or while the host is publishing a new one.
    #[must_use]
    pub fn waveform(&self) -> Option<Waveform> {
        self.waveform_at(SignalTap::Main)
    }

    /// Latest independent sweep of a pre-fader input to the first `mixer4`.
    /// Inputs are numbered 0–3 in patch order. Returns `None` for an absent
    /// input or when a complete sweep is unavailable.
    #[must_use]
    pub fn mixer_waveform(&self, input: usize) -> Option<Waveform> {
        let node = self
            .control
            .graph()
            .nodes
            .iter()
            .find(|n| n.kind == "mixer4")?
            .id;
        self.waveform_at(SignalTap::Inlet {
            node,
            port: u8::try_from(input).ok()?,
        })
    }

    /// Copy a selected signal's latest completed sweep without waiting for the publisher.
    /// Returns `None` for an unobserved signal or an unavailable sweep.
    #[must_use]
    pub fn waveform_at(&self, tap: SignalTap) -> Option<Waveform> {
        let latest = if tap == SignalTap::Main {
            &self.waveform
        } else {
            self.waveforms.get(tap)?
        };
        *latest.try_lock().ok()?
    }
}

fn unknown_slot() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, "unknown pattern node or slot")
}

#[derive(Debug)]
pub(crate) struct Monitor {
    state: watch::Sender<Playback>,
    capture: scope::Capture,
    captures: Vec<(SignalTap, scope::Capture)>,
}

impl Monitor {
    pub(crate) fn submit(&mut self, playback: &Playback, samples: &Block, taps: &[TapBlock]) {
        self.capture.submit_master(samples);
        for ((tap, capture), block) in self.captures.iter_mut().zip(taps) {
            debug_assert_eq!(*tap, block.tap);
            capture.submit(block.samples.iter().copied());
        }
        self.state.send_if_modified(|previous| {
            if &*previous == playback {
                return false;
            }
            previous.step = playback.step;
            previous.paused_step = playback.paused_step;
            previous.slots = playback.slots;
            previous.peaks = playback.peaks;
            previous.mixer_peaks = playback.mixer_peaks;
            previous.master_reduction = playback.master_reduction;
            previous.measurements.copy_from(&playback.measurements);
            true
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{OutputMode, PatternBank, PatternClip, Session};
    use tokio::sync::mpsc;

    #[test]
    fn bank_edits_follow_their_slots_and_a_full_queue_preserves_selection() -> io::Result<()> {
        let empty = || PatternClip {
            steps: vec![Step::new(); 16],
            slide: vec![false; 16],
            events: Vec::new(),
        };
        let bank = PatternBank {
            alias: "lead".into(),
            clips: vec![empty(), empty()],
        };
        let patch = crate::compile(
            "node lead tb303 steps=60\noutput left lead.out\noutput right lead.out",
        )?;
        let (_session, mut editor) =
            Session::with_pattern_banks(patch, 122, OutputMode::Headless, vec![bank])?;
        // Hold the receiver so the second command encounters a deterministically full queue.
        let (tx, mut rx) = mpsc::channel(1);
        editor.control.commands = tx;
        let node = editor.patterns()[0].node;
        let note = Note {
            number: 38,
            velocity: 115,
        };
        editor.set_step(node, 5, &[note])?;
        assert_eq!(
            editor.select_slot(node, 1).expect_err("full queue").kind(),
            io::ErrorKind::WouldBlock
        );
        assert_eq!(editor.selected_slot(node), Some(0));
        rx.try_recv().map_err(io::Error::other)?;
        editor.select_slot(node, 1)?;
        assert!(editor.patterns()[0].steps[5].is_empty());
        rx.try_recv().map_err(io::Error::other)?;
        editor.set_slot_slide(node, 0, 5, true)?;
        rx.try_recv().map_err(io::Error::other)?;
        editor.select_slot(node, 0)?;
        assert_eq!(editor.patterns()[0].steps[5].as_slice(), &[note]);
        assert!(editor.patterns()[0].slide[5]);
        assert!(editor.select_slot(node, 2).is_err());
        Ok(())
    }
}
