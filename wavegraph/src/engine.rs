//! Synchronous rendering of a compiled patch. The host supplies the audio clock.

use crate::{
    effects::{Effect, EffectStorage},
    nodes::{self, Message},
    sequencer::Sequence,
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
    bytecode::{Patch, Program},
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
        .map(|n| EffectStorage::new(&n.kind, RATE))
        .collect();
    let mut objects = Vec::<Box<Object<'_>>>::with_capacity(storage.len());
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
        let (object, sequence): (Box<Object<'_>>, _) = if voices::spec(&node.kind).is_some() {
            (
                Box::new(Voice::new(&node, RATE).map_err(at_node)?),
                Some(Sequence::from_node(&node).map_err(at_node)?),
            )
        } else {
            (
                Box::new(Effect::new(&node, RATE, bpm, storage).map_err(at_node)?),
                None,
            )
        };
        nodes.push(Node {
            id: u8::try_from(nodes.len()).map_err(invalid)?,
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
            events: heapless::Vec::new(),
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
    run(
        &mut Renderer {
            patch,
            tracks,
            buffers,
            outputs: compiled.outputs.map(usize::from),
            clock: Clock::new(RATE, bpm),
            start_on_first_block: true,
        },
        graph,
    )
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
    events: heapless::Vec<Event<Message>, MAX_EVENTS>,
}

pub(crate) struct Renderer<'run, 'node> {
    patch: Patch<'run, 'node, Message, I24, MAX_PORTS>,
    tracks: Vec<Track>,
    buffers: Vec<[I24; FRAMES]>,
    outputs: [usize; 2],
    clock: Clock,
    start_on_first_block: bool,
}

impl Renderer<'_, '_> {
    pub(crate) fn render(
        &mut self,
        commands: &[MidiCommand],
        output: &mut Block,
    ) -> io::Result<()> {
        if commands.len() > MAX_COMMANDS {
            return Err(invalid("too many MIDI commands for one render block"));
        }
        for track in &mut self.tracks {
            track.events.clear();
        }
        let start = core::mem::take(&mut self.start_on_first_block).then_some(MidiCommand::Play);
        for command in start.into_iter().chain(commands.iter().copied()) {
            let (channel, message) = match command {
                MidiCommand::Play => {
                    self.clock.restart();
                    (None, Message::Start)
                }
                MidiCommand::Stop => {
                    self.clock.playing = false;
                    (None, Message::Stop)
                }
                MidiCommand::NoteOn {
                    channel,
                    note,
                    velocity,
                } => (
                    Some(channel),
                    Message::Midi(MidiMessage::On(Note {
                        number: note,
                        velocity,
                    })),
                ),
                MidiCommand::NoteOff { channel, note } => {
                    (Some(channel), Message::Midi(MidiMessage::Off(note)))
                }
                MidiCommand::ControlChange {
                    channel,
                    controller,
                    value,
                } => (
                    Some(channel),
                    Message::Midi(MidiMessage::Control(controller, value)),
                ),
                MidiCommand::AllNotesOff { channel } => {
                    (Some(channel), Message::Midi(MidiMessage::Control(123, 0)))
                }
            };
            for track in &mut self.tracks {
                if channel.is_none() || track.channel == channel {
                    track
                        .events
                        .push(Event {
                            frame: 0,
                            port: 0,
                            message,
                        })
                        .map_err(|_| invalid("MIDI event capacity exceeded"))?;
                }
            }
        }
        self.clock.advance(FRAMES, |frame, half_step| {
            for track in &mut self.tracks {
                let Some(sequence) = &track.sequence else {
                    continue;
                };
                let mut full = false;
                let mut emit = |midi| {
                    full |= track
                        .events
                        .push(Event {
                            frame,
                            port: 0,
                            message: Message::Midi(midi),
                        })
                        .is_err();
                };
                if half_step.is_multiple_of(2) {
                    sequence.step(half_step / 2, &mut emit);
                } else {
                    sequence.release(half_step / 2, &mut emit);
                }
                if full {
                    return Err(invalid("pattern event capacity exceeded"));
                }
            }
            Ok(())
        })?;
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
    half_step: u64,
    playing: bool,
}

impl Clock {
    fn new(rate: u32, bpm: u16) -> Self {
        Self {
            threshold: 60 * u64::from(rate),
            increment: 8 * u64::from(bpm),
            phase: 0,
            half_step: 0,
            playing: false,
        }
    }

    fn restart(&mut self) {
        self.playing = true;
        self.phase = self.threshold;
        self.half_step = 0;
    }

    #[allow(
        clippy::arithmetic_side_effects,
        reason = "Phase is reduced below 60 * rate (u32) before adding 8 * tempo (at most 2400)."
    )]
    fn advance(
        &mut self,
        frames: usize,
        mut edge: impl FnMut(usize, u64) -> io::Result<()>,
    ) -> io::Result<()> {
        if self.playing {
            for frame in 0..frames {
                if self.phase >= self.threshold {
                    self.phase -= self.threshold;
                    edge(frame, self.half_step)?;
                    self.half_step = self.half_step.wrapping_add(1);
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
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn first_block_stop_overrides_autoplay_and_play_restarts_at_step_zero() {
        let source = "node kick tr808 steps=36!,-\noutput left kick.out\noutput right kick.out";
        with_renderer(compile(source).unwrap(), 122, |renderer, _| {
            let mut block = [[0; 2]; FRAMES];
            renderer.render(&[MidiCommand::Stop], &mut block)?;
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
                &[level(16, 0), level(17, 0), level(18, 0), level(19, 0)],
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
