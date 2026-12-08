//! Synchronous rendering of a compiled patch. The host supplies the audio clock.

use crate::{
    editor::Command,
    effects::{Effect, EffectStorage},
    nodes::{self, Message, Transport},
    sequencer::{Pattern, PatternClip, Sequence, Step, bank::Bank},
    voices::{self, Voice},
};
use core::sync::atomic::{AtomicU32, Ordering};
use std::io;
use wavegraph_audio::{Block, FRAMES};
use wavegraph_compiler::CompiledPatch;
use wavegraph_core::{
    Event, Port, Process,
    midi::{MidiMessage, Note},
};
use wavegraph_dsp::{
    bytecode::{Op, Patch, Program},
    dsp::Software,
};
use wavegraph_remote::{Channel, Graph, MidiCommand, Node, PortKind};
use wavegraph_sample::I24;

/// Graph sample rate in Hz, fixed at 44,100 to match the native TR-909 cymbal bank.
pub const RATE: u32 = 44_100;
const MAX_NODES: usize = u8::MAX as usize + 1;
const MAX_PORTS: usize = 16;
/// Maximum number of ordered RPC messages accepted in a render job.
pub(crate) const MAX_COMMANDS: usize = 64;
// The initial Start and up to six simultaneous drum strikes can share a block.
const MAX_EVENTS: usize = 1 + MAX_COMMANDS + 6;
type Object<'a> = dyn Process<Message, I24> + 'a;

pub(crate) fn compile(source: &str) -> io::Result<CompiledPatch> {
    wavegraph_compiler::compile(source, nodes::spec).map_err(invalid)
}

/// Construct and bind the graph once for the lifetime of this DSP session.
/// Native effects borrow their delay lines and the decoded schedule borrows its
/// bytecode. Keeping the render loop inside this callback preserves those borrows.
pub(crate) fn with_renderer<R>(
    compiled: CompiledPatch,
    bpm: u16,
    run: impl FnOnce(&mut Renderer<'_, '_>, Graph) -> io::Result<R>,
) -> io::Result<R> {
    if !(30..=300).contains(&bpm) {
        return Err(invalid("tempo must be between 30 and 300 BPM"));
    }
    let mut storage: Vec<_> = compiled
        .nodes
        .iter()
        .map(|n| EffectStorage::new(&n.kind))
        .collect();
    let mut objects = Vec::<Box<Object<'_>>>::with_capacity(storage.len());
    let master_reduction = storage.iter().find_map(|s| {
        if let EffectStorage::Master(meter) = s {
            Some(meter.clone())
        } else {
            None
        }
    });
    let mut nodes = Vec::with_capacity(storage.len());
    let mut tracks = Vec::with_capacity(storage.len());
    for (mut node, storage) in compiled.nodes.into_iter().zip(&mut storage) {
        let at_node = |msg: String| invalid(format!("line {} ({}): {msg}", node.line, node.alias));
        let channel = if let Some(index) = node.options.iter().position(|(key, _)| key == "ch") {
            let (_, text) = node.options.remove(index);
            let number = text
                .parse::<u8>()
                .ok()
                .and_then(|n| Channel::new(n).ok())
                .ok_or_else(|| {
                    at_node(format!(
                        "ch must be a MIDI channel from 1 to 16, found '{text}'"
                    ))
                })?;
            Some(number)
        } else {
            None
        };
        let id = u8::try_from(nodes.len()).map_err(invalid)?;
        let (object, sequence): (Box<Object<'_>>, _) = if voices::spec(&node.kind).is_some() {
            (
                Box::new(Voice::new(&node, RATE).map_err(at_node)?),
                Some(Sequence::from_node(id, &node).map_err(at_node)?),
            )
        } else {
            (
                Box::new(Effect::new(&node, RATE, bpm, storage).map_err(at_node)?),
                None,
            )
        };
        nodes.push(Node {
            id,
            generation: 1,
            alias: node.alias,
            kind: node.kind,
            midi_channel: channel,
            inlets: port_kinds(object.inlets()),
            outlets: port_kinds(object.outlets()),
        });
        objects.push(object);
        tracks.push(Track {
            channel,
            sequence,
            events: Vec::with_capacity(MAX_EVENTS),
        });
    }
    let mut objects: Vec<_> = objects
        .iter_mut()
        .map(|node| -> &mut Object<'_> { node.as_mut() })
        .collect();
    // The format permits up to 256 output buses. Every host node has a signal outlet.
    let program = Program::<256, MAX_PORTS>::decode(&compiled.bytecode).map_err(dsp_error)?;
    if compiled
        .outputs
        .iter()
        .any(|&bus| usize::from(bus) >= program.buses())
    {
        return Err(invalid(
            "stereo output selects a bus outside the compiled program",
        ));
    }
    let buffers = vec![[I24::default(); FRAMES]; program.buses()];
    let patch = program.bind(&mut objects).map_err(dsp_error)?;
    // Multiple embedded engines may live in one process. Keep the process ID
    // for its first session and assign a new epoch on each subsequent bind.
    static GENERATION: AtomicU32 = AtomicU32::new(0);
    let graph = Graph {
        session: std::process::id().wrapping_add(GENERATION.fetch_add(1, Ordering::Relaxed)),
        revision: 1,
        first_frame: 0,
        nodes,
        program: compiled.bytecode.clone(),
        outputs: compiled.outputs.to_vec(),
    };
    let mixer_inputs = mixer_inputs(&graph);
    run(
        &mut Renderer {
            patch,
            tracks,
            buffers,
            outputs: compiled.outputs.map(usize::from),
            mixer_inputs,
            master_reduction,
            clip_strips: Vec::new(),
            bank_nodes: Vec::new(),
            clock: Clock::new(RATE, bpm),
            tempo_change: None,
        },
        graph,
    )
}

/// The four pre-fader buses of the first mixer, resolved once before playback.
fn mixer_inputs(graph: &Graph) -> Option<[u8; 4]> {
    let mixer = graph.nodes.iter().find(|node| node.kind == "mixer4")?;
    let (_, mut code) = graph.program.split_first()?;
    while !code.is_empty() {
        let (op, rest) = Op::decode(code).ok()?;
        if let Op::Call { object, inputs, .. } = op
            && object == mixer.id
        {
            return inputs.try_into().ok();
        }
        code = rest;
    }
    None
}

/// Follow the actual bass output into a strip's audio inlet. The sidechain
/// inlet and unrelated strips must never receive a clip's local FX control.
fn clip_strips(graph: &Graph) -> io::Result<Vec<(usize, usize)>> {
    let mut bass_buses = Vec::new();
    let mut routes = Vec::new();
    let (_, mut code) = graph
        .program
        .split_first()
        .ok_or_else(|| invalid("missing program"))?;
    while !code.is_empty() {
        let (op, rest) = Op::decode(code).map_err(|_| invalid("invalid signal program"))?;
        match op {
            Op::Call {
                object,
                inputs,
                outputs,
            } => {
                let index = usize::from(object);
                let kind = &graph.nodes[index].kind;
                if matches!(kind.as_str(), "strip" | "strip4")
                    && let Some(&bus) = inputs.first()
                    && let Some(&Some(source)) = bass_buses.get(usize::from(bus))
                {
                    routes.push((source, index));
                }
                let source = (kind == "tb303").then_some(index);
                bass_buses.extend(core::iter::repeat_n(source, usize::from(outputs)));
            }
            Op::Gain { .. } | Op::Mix { .. } => bass_buses.push(None),
        }
        code = rest;
    }
    Ok(routes)
}

fn port_kinds(ports: &[Port]) -> Vec<PortKind> {
    ports
        .iter()
        .map(|port| match port {
            Port::Message => PortKind::Message,
            Port::Signal => PortKind::Signal,
        })
        .collect()
}

fn invalid(message: impl core::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.to_string())
}

fn dsp_error(error: wavegraph_dsp::bytecode::Error) -> io::Error {
    invalid(format!("DSP program: {error:?}"))
}

struct Track {
    channel: Option<Channel>,
    sequence: Option<Sequence>,
    events: Vec<Event<Message>>,
}

impl Track {
    /// Update sequencer-held gates before forwarding a command at frame zero.
    fn command(&mut self, message: Message) -> io::Result<()> {
        let mut send = |message| {
            push_event(
                &mut self.events,
                Event {
                    frame: 0,
                    port: 0,
                    message,
                },
            )
        };
        if let Some(sequence) = &mut self.sequence {
            match message {
                Message::Pause => {
                    if let Some(note) = sequence.pause() {
                        send(Message::Midi(MidiMessage::Off(note)))?;
                    }
                }
                Message::Start | Message::Stop => {
                    sequence.reset();
                    if let Some(bank) = &mut sequence.bank {
                        let mut result = Ok(());
                        bank.reset(|event| {
                            if result.is_ok() {
                                result = send(event);
                            }
                        });
                        result?;
                    }
                }
                Message::Midi(MidiMessage::Control(120 | 123, _)) => {
                    sequence.reset();
                    if let Some(bank) = &mut sequence.bank {
                        bank.all_notes_off();
                    }
                }
                _ => {}
            }
        }
        send(message)
    }
}

/// The audio thread cannot grow a lane's preallocated event buffer.
fn push_event(events: &mut Vec<Event<Message>>, event: Event<Message>) -> io::Result<()> {
    if events.len() == events.capacity() {
        return Err(invalid("render event capacity exceeded"));
    }
    events.push(event);
    Ok(())
}

pub(crate) struct Renderer<'run, 'node> {
    patch: Patch<'run, 'node, Message, I24, MAX_PORTS>,
    tracks: Vec<Track>,
    buffers: Vec<[I24; FRAMES]>,
    outputs: [usize; 2],
    mixer_inputs: Option<[u8; 4]>,
    master_reduction: Option<alloc::rc::Rc<core::cell::Cell<f32>>>,
    clip_strips: Vec<(usize, usize)>,
    bank_nodes: Vec<u8>,
    clock: Clock,
    tempo_change: Option<u16>,
}

impl Renderer<'_, '_> {
    pub(crate) fn set_tempo(&mut self, bpm: u16) {
        self.clock.increment = if self.clock.clip_ticks {
            32 * u64::from(bpm)
        } else {
            8 * u64::from(bpm)
        };
        self.tempo_change = Some(bpm);
    }

    pub(crate) fn patterns(&self) -> Vec<Pattern> {
        self.tracks
            .iter()
            .filter_map(|track| {
                track
                    .sequence
                    .as_ref()
                    .map(|sequence| sequence.pattern.clone())
            })
            .collect()
    }

    /// Apply a step validated by the controller against this session's immutable topology.
    pub(crate) fn set_step(&mut self, node: u8, slot: u8, index: usize, step: Step) {
        let sequence = self.tracks[usize::from(node)]
            .sequence
            .as_mut()
            .expect("validated sequencer node");
        if let Some(bank) = &mut sequence.bank {
            bank.set_step(slot, index, step);
        } else {
            sequence.pattern.steps[index] = step;
        }
    }

    pub(crate) fn set_slide(&mut self, node: u8, slot: u8, index: usize, value: bool) {
        let sequence = self.tracks[usize::from(node)]
            .sequence
            .as_mut()
            .expect("validated bass sequencer");
        if let Some(bank) = &mut sequence.bank {
            bank.set_slide(slot, index, value);
        } else {
            sequence.pattern.slide[index] = value;
        }
    }

    pub(crate) fn install_banks(
        &mut self,
        banks: Vec<(u8, Vec<PatternClip>)>,
        graph: &Graph,
    ) -> io::Result<()> {
        if banks.is_empty() {
            return Ok(());
        }
        self.clip_strips = clip_strips(graph)?;
        self.clip_strips
            .retain(|(source, _)| banks.iter().any(|(node, _)| usize::from(*node) == *source));
        // At 300 BPM a 32-PPQN tick is still longer than a 128-frame block.
        // Budget the old end tick plus the new first tick, generated edited
        // notes, and releases on transport changes or a bank switch.
        let mut capacities = vec![MAX_EVENTS; self.tracks.len()];
        for (node, clips) in banks {
            let largest_tick = clips
                .iter()
                .flat_map(|clip| clip.events.chunk_by(|a, b| a.tick == b.tick))
                .map(<[_]>::len)
                .max()
                .unwrap_or(0);
            let extra = largest_tick
                .saturating_mul(2)
                .saturating_add(12 + (MAX_COMMANDS + 1) * 3);
            capacities[usize::from(node)] = capacities[usize::from(node)].saturating_add(extra);
            for &(_, strip) in self
                .clip_strips
                .iter()
                .filter(|(source, _)| *source == usize::from(node))
            {
                capacities[strip] = capacities[strip].saturating_add(extra);
            }
            let sequence = self.tracks[usize::from(node)]
                .sequence
                .as_mut()
                .ok_or_else(|| invalid("unknown bank instrument"))?;
            sequence.bank = Some(Bank::new(clips, sequence.pattern.kind == "tb303"));
            self.bank_nodes.push(node);
        }
        for (track, capacity) in self.tracks.iter_mut().zip(capacities) {
            track
                .events
                .try_reserve_exact(capacity)
                .map_err(io::Error::other)?;
        }
        self.clock.clip_ticks = true;
        self.clock.increment = self.clock.increment.saturating_mul(4);
        Ok(())
    }

    pub(crate) fn select_slot(&mut self, node: u8, slot: u8) {
        let bank = self.tracks[usize::from(node)]
            .sequence
            .as_mut()
            .and_then(|s| s.bank.as_mut())
            .expect("validated bank slot");
        bank.select(slot);
        if self.clock.transport == Transport::Stopped {
            bank.reset(|_| {});
        }
    }

    #[cfg(any(unix, windows))]
    pub(crate) fn slot_positions(&self) -> [Option<(u8, crate::SlotPlayback)>; 4] {
        let mut positions = [None; 4];
        for (&node, out) in self.bank_nodes.iter().zip(&mut positions) {
            let bank = self.tracks[usize::from(node)]
                .sequence
                .as_ref()
                .and_then(|s| s.bank.as_ref())
                .expect("bound bank");
            let (slot, step) = bank.position();
            *out = Some((node, crate::SlotPlayback { slot, step }));
        }
        positions
    }

    /// Last sixteenth reached by the rendered block, counting from the last Start.
    pub(crate) fn playhead(&self) -> Option<u64> {
        (self.clock.transport == Transport::Playing).then(|| self.clock.step())
    }

    pub(crate) fn paused_step(&self) -> Option<u64> {
        (self.clock.transport == Transport::Paused).then(|| self.clock.step())
    }

    pub(crate) fn master_reduction(&self) -> f32 {
        self.master_reduction
            .as_ref()
            .map_or(0., |meter| meter.get())
    }

    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        reason = "Q23 fits exactly in f32. Dropping its low eight bits gives signed 16-bit PCM."
    )]
    pub(crate) fn mixer_taps(&self) -> ([f32; 4], Option<crate::scope::MixerBlock>) {
        let mut peaks = [0.; 4];
        let pcm = self.mixer_inputs.map(|inputs| {
            core::array::from_fn(|i| {
                let mut peak = 0;
                let bus = &self.buffers[usize::from(inputs[i])];
                let samples = core::array::from_fn(|frame| {
                    let q23 = bus[frame].inner();
                    peak = peak.max(q23.unsigned_abs());
                    (q23 >> 8) as i16
                });
                peaks[i] = peak as f32 / 8_388_608.0;
                samples
            })
        });
        (peaks, pcm)
    }

    #[cfg(test)]
    fn render(&mut self, commands: &[MidiCommand], output: &mut Block) -> io::Result<()> {
        self.render_commands(commands.iter().copied().map(Command::Midi), output)
    }

    pub(crate) fn render_commands(
        &mut self,
        commands: impl Iterator<Item = Command>,
        output: &mut Block,
    ) -> io::Result<()> {
        for track in &mut self.tracks {
            track.events.clear();
        }
        for command in commands {
            // Resolve against the DSP clock in queue order. Two quick clicks
            // can arrive before the UI has seen the first one take effect.
            let (channel, message) = match command {
                Command::Pause(true) | Command::ToggleTransport
                    if self.clock.transport == Transport::Playing =>
                {
                    self.clock.transport = Transport::Paused;
                    (None, Message::Pause)
                }
                Command::Pause(false) | Command::ToggleTransport
                    if self.clock.transport == Transport::Paused =>
                {
                    self.clock.transport = Transport::Playing;
                    (None, Message::Resume)
                }
                Command::Pause(_) => continue,
                Command::BankSteps(edits) => {
                    for edit in edits {
                        self.set_step(edit.node, edit.slot, edit.index, edit.notes);
                        self.set_slide(edit.node, edit.slot, edit.index, edit.slide);
                    }
                    continue;
                }
                Command::Scene(lanes) => {
                    for lane in lanes {
                        let bank = self.tracks[usize::from(lane.node)]
                            .sequence
                            .as_mut()
                            .and_then(|s| s.bank.as_mut())
                            .expect("validated rack scene");
                        bank.enable(lane.enabled);
                        self.select_slot(lane.node, lane.slot);
                    }
                    continue;
                }
                Command::Effect(node, edit) => {
                    self.tracks[usize::from(node)].command(Message::Effect(edit))?;
                    continue;
                }
                Command::Tempo(bpm) => {
                    self.set_tempo(bpm);
                    continue;
                }
                Command::Step {
                    node,
                    slot,
                    index,
                    notes,
                } => {
                    self.set_step(node, slot, index, notes);
                    continue;
                }
                Command::Slide {
                    node,
                    slot,
                    index,
                    slide,
                } => {
                    self.set_slide(node, slot, index, slide);
                    continue;
                }
                Command::Select { node, slot } => {
                    self.select_slot(node, slot);
                    continue;
                }
                Command::Midi(MidiCommand::Play) | Command::ToggleTransport => {
                    self.clock.restart();
                    (None, Message::Start)
                }
                Command::Midi(MidiCommand::Stop) => {
                    self.clock.transport = Transport::Stopped;
                    (None, Message::Stop)
                }
                Command::Midi(MidiCommand::NoteOn {
                    channel,
                    note,
                    velocity,
                }) => (
                    Some(channel),
                    Message::Midi(MidiMessage::On(Note {
                        number: note,
                        velocity,
                    })),
                ),
                Command::Midi(MidiCommand::NoteOff { channel, note }) => {
                    (Some(channel), Message::Midi(MidiMessage::Off(note)))
                }
                Command::Midi(MidiCommand::ControlChange {
                    channel,
                    controller,
                    value,
                }) => (
                    Some(channel),
                    Message::Midi(MidiMessage::Control(controller, value)),
                ),
                Command::Midi(MidiCommand::AllNotesOff { channel }) => {
                    (Some(channel), Message::Midi(MidiMessage::Control(123, 0)))
                }
            };
            for track in &mut self.tracks {
                if channel.is_none() || track.channel == channel {
                    track.command(message)?;
                }
            }
        }
        if let Some(bpm) = self.tempo_change.take() {
            for track in &mut self.tracks {
                if track.sequence.is_none() {
                    track.command(Message::Tempo(bpm))?;
                }
            }
        }
        let tick_scale = if self.clock.clip_ticks { 1 } else { 4 };
        self.clock.advance(FRAMES, |frame, tick| {
            let tick = tick.wrapping_mul(tick_scale);
            for track in &mut self.tracks {
                let Some(sequence) = &mut track.sequence else {
                    continue;
                };
                let mut full = false;
                let mut emit = |message| {
                    full |= push_event(
                        &mut track.events,
                        Event {
                            frame,
                            port: 0,
                            message,
                        },
                    )
                    .is_err();
                };
                if let Some(bank) = &mut sequence.bank {
                    bank.tick(tick, &mut emit);
                } else if tick.is_multiple_of(8) {
                    sequence.step(tick / 8, &mut emit);
                } else if tick % 8 == 4 {
                    sequence.release(tick / 8, &mut emit);
                }
                if full {
                    return Err(invalid("pattern event capacity exceeded"));
                }
            }
            Ok(())
        })?;
        for &(source, strip) in &self.clip_strips {
            let [source, strip] = self
                .tracks
                .get_disjoint_mut([source, strip])
                .map_err(invalid)?;
            for &event in &source.events {
                if matches!(
                    event.message,
                    Message::ClipControl(20, _) | Message::EndClip
                ) {
                    push_event(&mut strip.events, event)?;
                }
            }
        }
        let events: heapless::Vec<_, MAX_NODES> =
            self.tracks.iter().map(|t| t.events.as_slice()).collect();
        self.patch
            .render(&mut Software, &mut self.buffers, &events, |_, event| {
                Err(event)
            })
            .map_err(dsp_error)?;
        let [left, right] = self.outputs.map(|bus| &self.buffers[bus]);
        for ((dst, l), r) in output.iter_mut().zip(left).zip(right) {
            *dst = [l.inner(), r.inner()];
        }
        Ok(())
    }
}

/// Integer phase for steps and their halfway gate releases. Keep the fractional
/// sample across both block and pattern boundaries.
struct Clock {
    threshold: u64,
    increment: u64,
    phase: u64,
    tick: u64,
    clip_ticks: bool,
    transport: Transport,
}

impl Clock {
    fn new(rate: u32, bpm: u16) -> Self {
        Self {
            threshold: 60 * u64::from(rate),
            increment: 8 * u64::from(bpm),
            phase: 0,
            tick: 0,
            clip_ticks: false,
            transport: Transport::Stopped,
        }
    }

    fn restart(&mut self) {
        self.transport = Transport::Playing;
        self.phase = self.threshold;
        self.tick = 0;
    }

    fn step(&self) -> u64 {
        let last = self.tick.saturating_sub(1);
        if self.clip_ticks { last / 8 } else { last / 2 }
    }

    #[allow(
        clippy::arithmetic_side_effects,
        reason = "Phase is reduced below 60 * rate (u32) before adding at most 32 * 300."
    )]
    fn advance(
        &mut self,
        frames: usize,
        mut edge: impl FnMut(usize, u64) -> io::Result<()>,
    ) -> io::Result<()> {
        if self.transport == Transport::Playing {
            for frame in 0..frames {
                if self.phase >= self.threshold {
                    self.phase -= self.threshold;
                    edge(frame, self.tick)?;
                    self.tick = self.tick.wrapping_add(1);
                }
                self.phase += self.increment;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    reason = "Inputs and expected results are fixed test fixtures."
)]
mod tests {
    use super::*;

    #[test]
    fn an_edited_step_reaches_the_clock_and_its_routed_meter() {
        let source = "node kick tr808 steps=-
gain silence kick.out 0
node desk mixer4 levels=0,0,0,0
connect silence.out desk.a
connect kick.out desk.b
connect silence.out desk.c
connect silence.out desk.d
output left desk.dry
output right desk.dry";
        with_renderer(compile(source).unwrap(), 122, |renderer, _| {
            let patterns = renderer.patterns();
            let pattern = &patterns[0];
            assert_eq!(pattern.alias, "kick");
            let strike = Step::from_slice(&[Note {
                number: 36,
                velocity: 120,
            }])
            .unwrap();
            pattern.validate(0, &strike)?;
            assert!(pattern.validate(1, &strike).is_err());
            renderer.set_step(pattern.node, 0, 0, strike);
            let mut block = [[-1; 2]; FRAMES];
            renderer.render(&[MidiCommand::Play], &mut block)?;
            assert_eq!(renderer.playhead(), Some(0));
            let ([a, b, c, d], taps) = renderer.mixer_taps();
            assert_eq!([a, c, d], [0.0; 3]);
            assert!(b > 0.0);
            let [a, b, c, d] = taps.expect("first mixer");
            assert!([a, c, d].into_iter().flatten().all(|s| s == 0));
            assert!(b.iter().any(|&s| s != 0));
            assert!(block.iter().all(|frame| *frame == [0, 0]));
            renderer.render(&[MidiCommand::Stop], &mut block)?;
            assert_eq!(renderer.playhead(), None);
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn a_909_subpatch_routes_live_midi_on_its_assigned_channel() -> io::Result<()> {
        let source = "patch Drums
            node kit tr909 ch=10
            outlet mix kit.out
            outlet key kit.kick
        end
        node drums Drums
        output left drums.mix
        output right drums.key";
        let hit = |ch, note| MidiCommand::NoteOn {
            channel: Channel::new(ch).unwrap(),
            note,
            velocity: 110,
        };
        with_renderer(compile(source)?, 122, |renderer, _| {
            let mut block = [[0; 2]; FRAMES];
            renderer.render(&[hit(4, 36), hit(10, 49)], &mut block)?;
            assert_eq!(block, [[0; 2]; FRAMES]);
            renderer.render(&[hit(10, 40)], &mut block)?;
            assert!(block.iter().any(|frame| frame[0] != 0));
            assert!(block.iter().all(|frame| frame[1] == 0));
            renderer.render(&[hit(10, 35)], &mut block)?;
            assert!(block.iter().any(|frame| frame[1] != 0));
            Ok(())
        })
    }

    #[test]
    fn bytecode_outputs_and_midi_bindings_determine_the_rendered_pcm() {
        let source = "node kick tr808 ch=3\ngain muted kick.out 0\noutput left kick.out\noutput right muted.out";
        let strike = |ch| MidiCommand::NoteOn {
            channel: Channel::new(ch).unwrap(),
            note: 36,
            velocity: 120,
        };
        with_renderer(compile(source).unwrap(), 122, |renderer, _| {
            let mut block = [[-1; 2]; FRAMES];
            renderer.render(&[strike(4)], &mut block)?;
            assert!(block.iter().all(|frame| *frame == [0, 0]));
            renderer.render(&[strike(3)], &mut block)?;
            assert!(block.iter().any(|frame| frame[0] != 0));
            assert!(block.iter().all(|frame| frame[1] == 0));
            assert!(renderer.mixer_taps().1.is_none());
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn rapid_transport_toggles_follow_command_order_and_preserve_phase() -> io::Result<()> {
        use Command::ToggleTransport;

        let patch =
            compile("node acid tb303 steps=48\noutput left acid.out\noutput right acid.out")?;
        with_renderer(patch, 300, |renderer, _| {
            let mut block = [[0; 2]; FRAMES];
            renderer.render_commands([ToggleTransport, ToggleTransport].into_iter(), &mut block)?;
            assert_eq!(renderer.paused_step(), Some(0));
            assert_eq!(block, [[0; 2]; FRAMES]);

            renderer.render_commands([ToggleTransport].into_iter(), &mut block)?;
            for _ in 1..70 {
                renderer.render(&[], &mut block)?;
            }
            assert_eq!(renderer.playhead(), Some(4));
            let position = (renderer.clock.tick, renderer.clock.phase);
            renderer.render_commands(
                [ToggleTransport, ToggleTransport, ToggleTransport].into_iter(),
                &mut block,
            )?;
            assert_eq!(renderer.paused_step(), Some(4));
            assert_eq!((renderer.clock.tick, renderer.clock.phase), position);
            renderer.render_commands([ToggleTransport].into_iter(), &mut block)?;
            assert_eq!(renderer.playhead(), Some(4));
            Ok(())
        })
    }

    #[test]
    fn factory_clip_onset_uses_its_tick_inside_the_audio_block() -> io::Result<()> {
        let note = Note {
            number: 36,
            velocity: 116,
        };
        let mut clip = PatternClip {
            steps: vec![Step::new(); 16],
            slide: vec![false; 16],
            events: vec![crate::ClipEvent {
                tick: 1,
                message: MidiMessage::On(note),
            }],
        };
        clip.steps[0]
            .push(note)
            .map_err(|_| invalid("test step full"))?;
        let patch =
            compile("node bass tb303 steps=60!\noutput left bass.out\noutput right bass.out")?;
        with_renderer(patch, 120, |renderer, graph| {
            renderer.install_banks(vec![(0, vec![clip])], &graph)?;
            let mut block = [[0; 2]; FRAMES];
            // 44,100 * 60 / (120 * 32) = 689.0625. The first tick after
            // the downbeat falls on frame 690, 50 frames into the sixth block.
            renderer.render(&[MidiCommand::Play], &mut block)?;
            assert!(block.iter().all(|s| *s == [0, 0]));
            for _ in 1..5 {
                renderer.render(&[], &mut block)?;
                assert!(block.iter().all(|s| *s == [0, 0]));
            }
            let before_pause = (
                renderer.clock.tick,
                renderer.clock.phase,
                renderer.slot_positions(),
            );
            renderer.render_commands([Command::Pause(true)].into_iter(), &mut block)?;
            for _ in 0..48 {
                renderer.render(&[], &mut block)?;
                assert_eq!(renderer.playhead(), None);
                assert_eq!(renderer.paused_step(), Some(0));
            }
            assert_eq!(
                (
                    renderer.clock.tick,
                    renderer.clock.phase,
                    renderer.slot_positions()
                ),
                before_pause
            );
            renderer.render_commands([Command::Pause(false)].into_iter(), &mut block)?;
            assert!(
                renderer.tracks[0]
                    .events
                    .iter()
                    .any(|e| e.frame == 50 && e.message == Message::Midi(MidiMessage::On(note)))
            );
            assert!(block[..50].iter().all(|s| *s == [0, 0]));
            assert!(block[50..].iter().any(|s| *s != [0, 0]));
            renderer.render_commands([Command::Pause(true)].into_iter(), &mut block)?;
            assert!(
                renderer.tracks[0]
                    .events
                    .iter()
                    .any(|e| e.frame == 0
                        && e.message == Message::Midi(MidiMessage::Off(note.number)))
            );
            renderer.render_commands([Command::Pause(false)].into_iter(), &mut block)?;
            assert!(
                renderer.tracks[0]
                    .events
                    .iter()
                    .all(|e| e.message != Message::Midi(MidiMessage::On(note)))
            );
            Ok(())
        })
    }

    #[test]
    fn live_muffler_detents_match_the_patch_and_produce_three_distinct_signals() -> io::Result<()> {
        let mut signals = Vec::new();
        for (value, setting) in [(0, "off"), (64, "1"), (127, "2")] {
            let params = "wave=square cutoff=4000 accent=1";
            let patch = format!(
                "node live tb303 ch=1 {params}\nnode fixed tb303 ch=2 {params} muffler={setting}\noutput left live.out\noutput right fixed.out"
            );
            signals.push(with_renderer(compile(&patch)?, 122, |renderer, _| {
                let mut block = [[0; 2]; FRAMES];
                renderer.render(
                    &[MidiCommand::ControlChange {
                        channel: Channel::new(1)?,
                        controller: 18,
                        value,
                    }],
                    &mut block,
                )?;
                let strike = |ch| {
                    Ok::<_, io::Error>(MidiCommand::NoteOn {
                        channel: Channel::new(ch)?,
                        note: 48,
                        velocity: 127,
                    })
                };
                renderer.render(&[strike(1)?, strike(2)?], &mut block)?;
                let mut signal = Vec::new();
                for _ in 0..8 {
                    assert!(block.iter().all(|[l, r]| l == r), "Muffler {setting}");
                    signal.extend(block.map(|[l, _]| l));
                    renderer.render(&[], &mut block)?;
                }
                Ok(signal)
            })?);
        }
        assert_ne!(signals[0], signals[1]);
        assert_ne!(signals[1], signals[2]);
        assert_ne!(signals[0], signals[2]);
        Ok(())
    }

    #[test]
    fn a_slot_chosen_while_paused_launches_on_the_original_downbeat() -> io::Result<()> {
        let patch =
            compile("node bass tb303 steps=48\noutput left bass.out\noutput right bass.out")?;
        let clip = PatternClip {
            steps: vec![Step::new(); 16],
            slide: vec![false; 16],
            events: Vec::new(),
        };
        with_renderer(patch, 300, |renderer, graph| {
            renderer.install_banks(vec![(0, vec![clip.clone(), clip])], &graph)?;
            let mut block = [[0; 2]; FRAMES];
            renderer.render(&[MidiCommand::Play], &mut block)?;
            for _ in 1..70 {
                renderer.render(&[], &mut block)?;
            }
            assert_eq!(renderer.playhead(), Some(4));
            renderer.render_commands(
                [Command::Pause(true), Command::Select { node: 0, slot: 1 }].into_iter(),
                &mut block,
            )?;
            for _ in 0..80 {
                renderer.render(&[], &mut block)?;
            }
            assert_eq!(renderer.paused_step(), Some(4));
            let position = |renderer: &Renderer<'_, '_>| renderer.slot_positions()[0].unwrap().1;
            assert_eq!(position(renderer), crate::SlotPlayback { slot: 0, step: 4 });
            renderer.render_commands([Command::Pause(false)].into_iter(), &mut block)?;
            for _ in 0..220 {
                if position(renderer).slot == 1 {
                    break;
                }
                renderer.render(&[], &mut block)?;
            }
            assert_eq!(renderer.playhead(), Some(16));
            assert_eq!(position(renderer), crate::SlotPlayback { slot: 1, step: 0 });
            renderer.render(&[MidiCommand::Play], &mut block)?;
            assert_eq!(renderer.playhead(), Some(0));
            assert_eq!(position(renderer), crate::SlotPlayback { slot: 1, step: 0 });
            Ok(())
        })
    }

    #[test]
    fn bass_line_knobs_reach_their_sound_parameters() -> io::Result<()> {
        // Play two 303s into separate channels. One gets a live CC; the other
        // gets the equivalent patch setting. Accent needs an accented note,
        // while decay controls the envelope on an unaccented note.
        for (cc, value, played, reference) in [
            (104, 0, "36", "steps=24"),
            (104, 127, "36", "steps=48"),
            (74, 127, "36", "steps=36 cutoff=8000"),
            (71, 127, "36", "steps=36 resonance=1"),
            (12, 127, "36", "steps=36 env=6"),
            (75, 127, "36", "steps=36 decay=2"),
            (16, 127, "36!", "steps=36! accent=1"),
        ] {
            let patch = format!(
                "node live tb303 ch=1 steps={played}\nnode fixed tb303 {reference}\n\
                 output left live.out\noutput right fixed.out"
            );
            let command = MidiCommand::ControlChange {
                channel: Channel::new(1)?,
                controller: cc,
                value,
            };
            for commands in [&[MidiCommand::Play][..], &[MidiCommand::Play, command][..]] {
                with_renderer(compile(&patch)?, 122, |renderer, _| {
                    let mut block = [[0; 2]; FRAMES];
                    renderer.render(commands, &mut block)?;
                    let equal = block.iter().all(|[left, right]| left == right);
                    assert_eq!(equal, commands.len() == 2, "CC {cc} value {value}");
                    Ok(())
                })?;
            }
        }
        Ok(())
    }

    #[test]
    fn factory_clip_shape_reaches_only_its_own_channel_insert() -> io::Result<()> {
        let graph = crate::check(compile(crate::RACK_3389)?, 122)?;
        let names: Vec<_> = clip_strips(&graph)?
            .into_iter()
            .map(|(src, dest)| {
                (
                    graph.nodes[src].alias.as_str(),
                    graph.nodes[dest].alias.as_str(),
                )
            })
            .collect();
        assert_eq!(names, [("acid", "strip1"), ("harmony", "strip2")]);
        Ok(())
    }

    #[test]
    fn first_block_stop_overrides_autoplay_and_play_restarts_at_step_zero() {
        let source = "node kick tr808 steps=36!,-\noutput left kick.out\noutput right kick.out";
        with_renderer(compile(source).unwrap(), 122, |renderer, _| {
            let mut block = [[0; 2]; FRAMES];
            renderer.render(&[MidiCommand::Play, MidiCommand::Stop], &mut block)?;
            assert!(block.iter().all(|frame| *frame == [0, 0]));
            renderer.render(&[MidiCommand::Play], &mut block)?;
            assert!(block.iter().any(|frame| *frame != [0, 0]));
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn renders_all_256_addressable_nodes_without_remote_discovery() {
        use core::fmt::Write as _;

        let mut source = String::new();
        for id in 0..=u8::MAX {
            writeln!(source, "node bass{id} tb303").unwrap();
        }
        source.push_str("output left bass0.out\noutput right bass255.out");
        with_renderer(compile(&source).unwrap(), 122, |renderer, graph| {
            assert_eq!(graph.nodes.len(), 256);
            assert_eq!(graph.outputs, [0, 255]);
            renderer.render(&[], &mut [[0; 2]; FRAMES])
        })
        .unwrap();
    }

    #[test]
    fn sequencer_keeps_fractional_sample_time_across_block_boundaries() {
        let mut clock = Clock::new(44_100, 122);
        clock.restart();
        let mut edges = Vec::new();
        for block in 0..500 {
            clock
                .advance(FRAMES, |offset, half| {
                    assert_eq!(half, edges.len() as u64);
                    edges.push(u64::try_from(block * FRAMES + offset).unwrap());
                    Ok(())
                })
                .unwrap();
        }
        assert!(edges.len() > 20);
        for (half, actual) in (0u64..).zip(edges) {
            assert_eq!(actual, (half * 44_100 * 60).div_ceil(122 * 8));
        }
    }

    #[test]
    fn tempo_changes_keep_the_fraction_of_the_current_step() {
        with_renderer(
            compile("node kick tr808 steps=36\noutput left kick.out\noutput right kick.out")
                .unwrap(),
            120,
            |renderer, _| {
                let clock = &mut renderer.clock;
                clock.restart();
                let mut edges = Vec::new();
                clock.advance(2_205, |frame, edge| {
                    edges.push((frame, edge));
                    Ok(())
                })?;
                renderer.set_tempo(60);
                renderer.clock.advance(2_000, |frame, edge| {
                    edges.push((frame, edge));
                    Ok(())
                })?;
                // The half-step was 80% complete. The remaining 20% now takes
                // 1,102.5 samples at 60 BPM.
                assert_eq!(edges, [(0, 0), (1_103, 1)]);
                Ok(())
            },
        )
        .unwrap();
    }

    #[test]
    fn the_3389_file_plays_through_its_mixer_and_stereo_returns() {
        let compiled = compile(include_str!("../patches/3389.wg")).unwrap();
        with_renderer(compiled, 122, |renderer, graph| {
            let mixer = graph.node("mixer").unwrap().midi_channel.unwrap();
            assert!(
                graph
                    .connections()
                    .unwrap()
                    .iter()
                    .any(|cord| cord.source == "drums909.out1" && cord.destination == "strip1.in2")
            );
            let level = |controller, value| MidiCommand::ControlChange {
                channel: mixer,
                controller,
                value,
            };
            let mut block = [[0; 2]; FRAMES];
            renderer.render(
                &[
                    MidiCommand::Play,
                    level(16, 0),
                    level(17, 0),
                    level(18, 0),
                    level(19, 0),
                ],
                &mut block,
            )?;
            assert!(block.iter().all(|frame| *frame == [0, 0]));
            renderer.render(&[level(16, 64)], &mut block)?;
            let mut audible = false;
            let mut stereo = false;
            for _ in 0..180 {
                renderer.render(&[], &mut block)?;
                audible |= block.iter().any(|frame| *frame != [0, 0]);
                stereo |= block.iter().any(|[left, right]| left != right);
            }
            assert!(
                audible,
                "the bass pattern should reach the master through strip 1"
            );
            assert!(
                stereo,
                "the patch pans its reverb and delay to different sides"
            );
            Ok(())
        })
        .unwrap();
    }
}
