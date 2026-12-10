//! Bounded discovery of the graph last accepted by the audio output.

use crate::{
    instrument::{AudioProcess, Part, routing},
    panel::{CHANNELS, RackBindings, TrackBinding},
    sequencer::{SeqPage, Sequencer, save::SaveStatus},
};
use core::fmt::Write as _;
use heapless::String;
use wavegraph_dsp::Port;
#[cfg(test)]
use wavegraph_remote::protocol::decode;
use wavegraph_remote::protocol::{
    ErrorCode, GraphRequest, MAX_FRAME, MAX_PAYLOAD, Message, NodeRef, SnapshotMeta, encode,
    snapshot_request,
};

const NODES: usize = 9;
const PORTS: usize = 8;
const CODE_CHUNK: usize = 48;

/// Capture immutable port declarations before the audio worker takes its nodes.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Ports {
    inlets: [u8; PORTS],
    outlets: [u8; PORTS],
    inputs: usize,
    outputs: usize,
}

pub(super) fn catalog(nodes: &[&mut AudioProcess<'_>; NODES]) -> [Ports; NODES] {
    nodes.each_ref().map(|node| {
        let mut ports = Ports::default();
        let encode = |port: &Port| u8::from(*port == Port::Message);
        ports.inputs = node.inlets().len();
        ports.outputs = node.outlets().len();
        assert!(ports.inputs <= PORTS && ports.outputs <= PORTS);
        for (slot, port) in ports.inlets.iter_mut().zip(node.inlets()) {
            *slot = encode(port);
        }
        for (slot, port) in ports.outlets.iter_mut().zip(node.outlets()) {
            *slot = encode(port);
        }
        ports
    })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Applied {
    tracks: [TrackBinding; CHANNELS],
    half_gain: bool,
}

/// Only successful DAC submissions publish this small control-side copy.
#[derive(Clone, Copy, Debug, Default)]
pub struct Snapshot {
    applied: Option<Applied>,
    revision: u32,
    first_frame: u64,
}

impl Snapshot {
    pub(super) fn publish(&mut self, rack: &RackBindings, half_gain: bool, first_frame: u64) {
        let next = Applied {
            tracks: rack.tracks(),
            half_gain,
        };
        if self.applied != Some(next) {
            self.applied = Some(next);
            self.revision = self.revision.wrapping_add(1);
            self.first_frame = first_frame;
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum Stage {
    Begin,
    Node(u8),
    Code(usize),
    End,
}

#[derive(Clone, Copy, Debug)]
struct Reply {
    request: u32,
    session: u32,
    snapshot: Snapshot,
    applied: Applied,
    stage: Stage,
    instance_names: bool,
}

/// One captured snapshot and one bounded SysEx record in each direction.
pub(super) struct Responder {
    ports: [Ports; NODES],
    rx: [u8; MAX_FRAME],
    rx_len: usize,
    tx: [u8; MAX_FRAME],
    tx_len: usize,
    tx_at: usize,
    reply: Option<Reply>,
    error: Option<(u32, ErrorCode)>,
}

impl Responder {
    pub(super) fn new(ports: [Ports; NODES]) -> Self {
        Self {
            ports,
            rx: [0; MAX_FRAME],
            rx_len: 0,
            tx: [0; MAX_FRAME],
            tx_len: 0,
            tx_at: 0,
            reply: None,
            error: None,
        }
    }

    pub(super) fn reset(&mut self) {
        self.rx_len = 0;
        self.tx_len = 0;
        self.tx_at = 0;
        self.reply = None;
        self.error = None;
    }

    pub(super) fn pending(&self) -> bool {
        self.tx_at < self.tx_len || self.reply.is_some() || self.error.is_some()
    }

    /// Other channel messages and SysEx must wait until this record's F7.
    pub(super) fn frame_open(&self) -> bool {
        self.tx_at != 0 && self.tx_at < self.tx_len
    }

    /// Observe cable-zero SysEx; normal MIDI is still handled by the input task.
    #[cfg(test)]
    pub(super) fn receive(&mut self, packet: [u8; 4], snapshot: Snapshot, session: u32) {
        self.receive_with_bank(packet, snapshot, session, |_, _, _| 0);
    }

    pub(super) fn receive_with_bank(
        &mut self,
        packet: [u8; 4],
        snapshot: Snapshot,
        session: u32,
        bank_reply: impl FnOnce(u32, wavegraph_remote::bank::Record<'_>, &mut [u8]) -> usize,
    ) {
        if packet[0] >> 4 != 0 {
            return;
        }
        let (len, end) = match packet[0] {
            4 => (3, false),
            5 => (1, true),
            6 => (2, true),
            7 => (3, true),
            15 if packet[1] >= 0xf8 => return, // Realtime can interrupt SysEx.
            _ => {
                self.rx_len = 0;
                return;
            }
        };
        let bytes = &packet[1..=len];
        if bytes[0] == 0xf0 {
            self.rx_len = 0;
        } else if self.rx_len == 0 {
            return;
        }
        if bytes.iter().enumerate().any(|(i, &byte)| {
            byte >= 128
                && !(byte == 0xf0 && i == 0 && self.rx_len == 0)
                && !(byte == 0xf7 && end && i.saturating_add(1) == len)
        }) || (end && bytes.last() != Some(&0xf7))
            || self.rx_len.saturating_add(len) > MAX_FRAME
        {
            self.rx_len = 0;
            return;
        }
        let next = self.rx_len.saturating_add(len);
        self.rx[self.rx_len..next].copy_from_slice(bytes);
        self.rx_len = next;
        if !end {
            return;
        }
        self.rx_len = 0;
        let mut scratch = [0; MAX_PAYLOAD];
        let frame = &self.rx[..next];
        if wavegraph_remote::bank::is_bank(frame) {
            if let Ok((id, record)) = wavegraph_remote::bank::decode(frame, &mut scratch) {
                if self.pending() {
                    self.error.get_or_insert((id, ErrorCode::Busy));
                } else {
                    self.tx_at = 0;
                    self.tx_len = bank_reply(id, record, &mut self.tx);
                }
            }
            return;
        }
        let Some((request, query)) = snapshot_request(frame) else {
            return;
        };
        if self.pending() {
            self.error.get_or_insert((request, ErrorCode::Busy));
        } else if query == GraphRequest::Unsupported {
            self.error = Some((request, ErrorCode::Unsupported));
        } else if let Some(applied) = snapshot.applied {
            self.reply = Some(Reply {
                request,
                session,
                snapshot,
                applied,
                stage: Stage::Begin,
                instance_names: query == GraphRequest::Instances,
            });
        } else {
            self.error = Some((request, ErrorCode::NotReady));
        }
    }

    /// Offer a prefix of exactly one record. Advance only by the accepted count.
    pub(super) fn packets(&mut self, output: &mut [[u8; 4]]) -> usize {
        if self.tx_at == self.tx_len {
            self.prepare();
        }
        let mut count: usize = 0;
        for (slot, chunk) in output
            .iter_mut()
            .zip(self.tx[self.tx_at..self.tx_len].chunks(3))
        {
            *slot = [0; 4];
            slot[0] = if chunk.last() == Some(&0xf7) {
                match chunk.len() {
                    1 => 5,
                    2 => 6,
                    _ => 7,
                }
            } else {
                4
            };
            slot[1..=chunk.len()].copy_from_slice(chunk);
            count = count.saturating_add(1);
        }
        count
    }

    pub(super) fn sent(&mut self, packets: usize) {
        self.tx_at = self
            .tx_at
            .saturating_add(packets.saturating_mul(3))
            .min(self.tx_len);
    }

    fn prepare(&mut self) {
        self.tx_at = 0;
        self.tx_len = 0;
        let Some(reply) = &mut self.reply else {
            if let Some((request, error)) = self.error.take() {
                self.tx_len = encode(request, Message::Error(error), &mut self.tx)
                    .expect("bounded error record");
            }
            return;
        };
        let route = routing(reply.applied.half_gain);
        let code = route.code;
        let mut alias = String::<32>::new();
        let message = match reply.stage {
            Stage::Begin => {
                reply.stage = Stage::Node(0);
                Message::Begin {
                    meta: SnapshotMeta {
                        session: reply.session,
                        revision: reply.snapshot.revision,
                        first_frame: reply.snapshot.first_frame,
                        nodes: u8::try_from(NODES).expect("nine graph objects"),
                        code_len: u16::try_from(code.len()).expect("small built-in graph"),
                    },
                    outputs: &route.outputs,
                }
            }
            Stage::Node(id) => {
                reply.stage = if usize::from(id) + 1 == NODES {
                    Stage::Code(0)
                } else {
                    Stage::Node(id.saturating_add(1))
                };
                Message::Node(node(
                    id,
                    &reply.applied,
                    reply.instance_names,
                    &self.ports,
                    &mut alias,
                ))
            }
            Stage::Code(offset) => {
                let end = offset.saturating_add(CODE_CHUNK).min(code.len());
                reply.stage = if end == code.len() {
                    Stage::End
                } else {
                    Stage::Code(end)
                };
                Message::Code {
                    offset: u16::try_from(offset).expect("small built-in graph"),
                    bytes: &code[offset..end],
                }
            }
            Stage::End => Message::End,
        };
        self.tx_len =
            encode(reply.request, message, &mut self.tx).expect("bounded built-in graph record");
        if message == Message::End {
            self.reply = None;
        }
    }
}

fn node<'a>(
    id: u8,
    applied: &Applied,
    instance_names: bool,
    ports: &'a [Ports; NODES],
    alias: &'a mut String<32>,
) -> NodeRef<'a> {
    let i = usize::from(id);
    let (name, kind, generation, midi_channel) = if let Some(track) = applied.tracks.get(i) {
        let (name, kind) = match track.instrument.kind {
            Part::Mono => ("mono", "wavegraph-monosynth"),
            Part::Organ => ("organ", "wavegraph-organ"),
            Part::Bass => ("tb303", "wavegraph-303"),
            Part::Tr909 => ("tr909", "wavegraph-909"),
            Part::Tr808 => ("tr808", "wavegraph-808"),
            Part::Supersaw => ("supersaw", "wavegraph-supersaw"),
            Part::Wavetable => ("wavetable", "wavegraph-wavetable"),
            Part::Fm => ("fm", "wavegraph-fm"),
            Part::Sampler => ("sampler", "wavegraph-sampler"),
            Part::Hoover => ("hoover", "wavegraph-hoover"),
            Part::Polysynth => ("polysynth", "wavegraph-polysynth"),
        };
        (name, kind, track.generation, Some(track.strip as u8))
    } else {
        let name = ["mixer", "reverb", "delay", "inserts", "master"]
            [i.checked_sub(CHANNELS).expect("effect object ID")];
        let kind = if id == 7 {
            "wavegraph-fm1"
        } else {
            "wavegraph-fx"
        };
        (name, kind, 0, None)
    };
    alias.push_str(name).expect("short built-in alias");
    if let Some(track) = applied.tracks.get(i) {
        if instance_names {
            write!(alias.as_mut_view(), "_{}", track.instrument.number())
                .expect("bounded kind and ten decimal digits");
        } else {
            let duplicate = applied.tracks[..i]
                .iter()
                .filter(|old| old.instrument.kind == track.instrument.kind)
                .count();
            if duplicate != 0 {
                write!(alias.as_mut_view(), "{}", duplicate.saturating_add(1))
                    .expect("four possible instances");
            }
        }
    }
    let ports = &ports[i];
    NodeRef {
        id,
        generation,
        alias,
        kind,
        midi_channel,
        inlets: &ports.inlets[..ports.inputs],
        outlets: &ports.outlets[..ports.outputs],
    }
}

/// MIDI Start and Stop are applied by the existing panel transport owner.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum TransportCommand {
    Start,
    Stop,
}

/// Transport survives a note-queue overflow, but never a USB session change.
#[derive(Clone, Copy, Debug, Default)]
pub struct TransportInbox {
    session: Option<u32>,
    pending: Option<TransportCommand>,
}

impl TransportInbox {
    pub(super) fn connect(&mut self, session: Option<u32>) {
        if self.session != session {
            self.session = session;
            self.pending = None;
        }
    }

    pub(super) fn receive(&mut self, command: TransportCommand) {
        if self.session.is_some() {
            self.pending = Some(command);
        }
    }

    pub(super) fn take(&mut self) -> Option<TransportCommand> {
        self.pending.take()
    }
}

impl TransportCommand {
    pub(super) fn decode([header, status, _, _]: [u8; 4]) -> Option<Self> {
        match (header, status) {
            (15, 0xfa) => Some(Self::Start),
            (15, 0xfc) => Some(Self::Stop),
            _ => None,
        }
    }

    pub(super) fn apply(self, seq: &mut Sequencer) {
        if seq.save == SaveStatus::Saving {
            return;
        }
        match self {
            Self::Start => {
                if seq.transport.playing() {
                    seq.transport.toggle();
                }
                seq.transport.toggle();
            }
            Self::Stop if seq.transport.playing() => seq.transport.toggle(),
            Self::Stop => (),
        }
        if !seq.transport.playing() && seq.page == Some(SeqPage::Record) {
            seq.back();
        }
    }
}

#[cfg(test)]
#[allow(
    clippy::arithmetic_side_effects,
    clippy::panic,
    clippy::std_instead_of_alloc,
    reason = "Host tests use small fixture indices and fail on unexpected wire records."
)]
mod tests {
    use super::*;
    use crate::panel::{Channel, Navigation};
    use std::vec::Vec;

    fn snapshot() -> Snapshot {
        let mut snapshot = Snapshot::default();
        snapshot.publish(&Navigation::INITIAL.rack, false, 256);
        snapshot
    }

    #[test]
    fn catalog_preserves_native_message_and_signal_port_order() {
        #[derive(Clone, Copy)]
        struct Object;
        impl wavegraph_dsp::Process<crate::instrument::Message, wavegraph_sample::I24> for Object {
            fn inlets(&self) -> &[Port] {
                &[Port::Message, Port::Signal]
            }

            fn outlets(&self) -> &[Port] {
                &[Port::Signal, Port::Signal, Port::Message]
            }

            fn process(
                &mut self,
                _: &mut wavegraph_dsp::ProcessContext<
                    '_,
                    '_,
                    crate::instrument::Message,
                    wavegraph_sample::I24,
                >,
            ) {
            }
        }
        let mut objects = [Object; NODES];
        let nodes = objects
            .each_mut()
            .map(|object| -> &mut AudioProcess<'_> { object });
        for ports in catalog(&nodes) {
            assert_eq!(&ports.inlets[..ports.inputs], &[1, 0]);
            assert_eq!(&ports.outlets[..ports.outputs], &[0, 0, 1]);
        }
    }

    fn query(target: &mut Responder, snapshot: Snapshot, request: u32) {
        let mut frame = [0; MAX_FRAME];
        let len = encode(request, Message::Query, &mut frame).expect("query");
        for chunk in frame[..len].chunks(3) {
            let mut packet = [0; 4];
            packet[0] = if chunk.last() == Some(&0xf7) {
                4 + u8::try_from(chunk.len()).expect("three MIDI bytes")
            } else {
                4
            };
            packet[1..=chunk.len()].copy_from_slice(chunk);
            target.receive(packet, snapshot, 7);
            target.receive([15, 0xf8, 0, 0], snapshot, 7);
        }
    }

    fn drain(target: &mut Responder) -> Vec<Vec<u8>> {
        let mut records = Vec::new();
        let mut frame = Vec::new();
        let mut packets = [[0; 4]; 2];
        while target.pending() {
            let count = target.packets(&mut packets);
            assert_ne!(count, 0);
            let first = packets[0];
            target.sent(0);
            assert_eq!(target.packets(&mut packets), count);
            assert_eq!(packets[0], first, "a busy endpoint retains its prefix");
            let len = match first[0] {
                4 | 7 => 3,
                5 => 1,
                6 => 2,
                _ => panic!("SysEx packet"),
            };
            frame.extend_from_slice(&first[1..=len]);
            target.sent(1); // Exercise partial acceptance even with two offered.
            if frame.last() == Some(&0xf7) {
                records.push(core::mem::take(&mut frame));
            } else {
                assert!(target.frame_open());
            }
        }
        assert!(frame.is_empty());
        records
    }

    #[test]
    fn bank_sysex_survives_midi_clock_and_partial_usb_writes() {
        use wavegraph_remote::bank::{self, Record};
        let mut target = Responder::new([Ports::default(); NODES]);
        let mut wire = [0; MAX_FRAME];
        let bytes = [0x81; bank::CHUNK];
        let len = bank::encode(
            42,
            Record::Data {
                offset: 0x180,
                bytes: &bytes,
            },
            &mut wire,
        )
        .expect("bank frame");
        for chunk in wire[..len].chunks(3) {
            let mut packet = [0; 4];
            packet[0] = if chunk.last() == Some(&0xf7) {
                4u8.saturating_add(u8::try_from(chunk.len()).expect("packet"))
            } else {
                4
            };
            packet[1..=chunk.len()].copy_from_slice(chunk);
            target.receive_with_bank(packet, Snapshot::default(), 1, |id, msg, out| {
                assert_eq!(
                    msg,
                    Record::Data {
                        offset: 0x180,
                        bytes: &bytes
                    }
                );
                bank::encode(id, Record::Ack(0x1c8), out).expect("bank ack")
            });
            target.receive([15, 0xf8, 0, 0], Snapshot::default(), 1);
        }
        let records = drain(&mut target);
        assert_eq!(records.len(), 1);
        assert_eq!(
            bank::decode(&records[0], &mut [0; MAX_PAYLOAD]),
            Ok((42, Record::Ack(0x1c8)))
        );
    }

    #[test]
    fn captures_one_applied_graph_across_fragmented_transfers() {
        let mut target = Responder::new([Ports::default(); NODES]);
        let mut current = snapshot();
        query(&mut target, current, 42);
        let mut changed = Navigation::INITIAL.rack;
        assert!(changed.replace(Channel::One, Part::Hoover));
        current.publish(&changed, true, 512);
        let mut code = Vec::new();
        let mut nodes = Vec::new();
        let records = drain(&mut target);
        for (i, record) in records.iter().enumerate() {
            let mut scratch = [0; MAX_PAYLOAD];
            let (request, message) = decode(record, &mut scratch).expect("response");
            assert_eq!(request, 42);
            match message {
                Message::Begin { meta, outputs } => {
                    assert_eq!(i, 0);
                    assert_eq!(meta.session, 7);
                    assert_eq!(meta.first_frame, 256);
                    assert_eq!(meta.revision, 1);
                    assert_eq!(meta.nodes, 9);
                    assert_eq!(outputs, &[19, 20]);
                }
                Message::Node(node) => nodes.push((node.id, node.alias.to_owned())),
                Message::Code { offset, bytes } => {
                    assert_eq!(usize::from(offset), code.len());
                    code.extend_from_slice(bytes);
                }
                Message::End => assert_eq!(i + 1, records.len()),
                _ => panic!("snapshot record"),
            }
        }
        assert_eq!(code, routing(false).code);
        assert_eq!(nodes.len(), NODES);
        assert_ne!(nodes[0].1, "hoover");
        query(&mut target, current, 43);
        let records = drain(&mut target);
        let mut scratch = [0; MAX_PAYLOAD];
        let (_, Message::Begin { meta, outputs }) =
            decode(&records[0], &mut scratch).expect("new snapshot")
        else {
            panic!("snapshot begins with metadata")
        };
        assert_eq!(outputs, &[21, 22]);
        assert_eq!((meta.revision, meta.first_frame), (2, 512));
    }

    #[test]
    fn host_client_walks_both_routes_from_the_real_nine_process_catalog() {
        use crate::{
            inserts::ChannelInserts,
            instrument::{DRY_HEADROOM, FxMixer, FxNode, Master, Node, Programs, RoutedEvents},
            sequencer::DrumKits,
        };
        use core::time::Duration;
        use std::{collections::VecDeque, io};
        use wavegraph_fx::{ChannelMixer, Delay, Reverb};
        use wavegraph_remote::{Client, PortKind, Transport};

        struct Loopback {
            responder: Responder,
            snapshot: Snapshot,
            received: VecDeque<Vec<u8>>,
        }
        impl Transport for Loopback {
            fn send(&mut self, message: &[u8]) -> io::Result<()> {
                // Use the actual client request bytes, through USB-MIDI packet
                // framing and the firmware's bounded receive state machine.
                for chunk in message.chunks(3) {
                    let mut packet = [0; 4];
                    packet[0] = if chunk.last() == Some(&0xf7) {
                        match chunk.len() {
                            1 => 5,
                            2 => 6,
                            _ => 7,
                        }
                    } else {
                        4
                    };
                    packet[1..=chunk.len()].copy_from_slice(chunk);
                    self.responder.receive(packet, self.snapshot, 9);
                }
                self.received.extend(drain(&mut self.responder));
                Ok(())
            }

            fn receive(&mut self, _: Duration) -> io::Result<Vec<u8>> {
                self.received
                    .pop_front()
                    .ok_or_else(|| io::Error::new(io::ErrorKind::TimedOut, "no loopback response"))
            }
        }

        let rate = (44_100, 1);
        let kernels = crate::simd::Kernels::detect();
        let tuning = wavegraph_monosynth::Tuning::new(rate.0, rate.1).expect("sample clock");
        let organ = crate::organ::instrument(rate.0, rate.1);
        let drums = DrumKits::new(rate);
        let [one, two, three, four] =
            &mut core::array::from_fn(|_| Node::new(&tuning, &organ, &drums, 44_100.0, kernels));
        let mut mixer = FxMixer(
            ChannelMixer::new()
                .with_boost()
                .with_dry_headroom(DRY_HEADROOM),
        );
        let mut echo = vec![0; crate::bass::space::echo_samples(rate.0)];
        let mut plate = vec![0.0; crate::bass::space::plate_samples(rate.0)];
        let mut master = Master::new(rate.0, &mut echo, &mut plate, kernels);
        let mut tank = [0; wavegraph_fx::REVERB_SAMPLES];
        let mut reverb = FxNode(Reverb::new(&mut tank));
        let mut line = vec![0; 44_118];
        let mut delay = FxNode(Delay::new(&mut line, rate.0).expect("delay sample clock"));
        let mut inserts = ChannelInserts::new(rate.0, kernels);
        let mut nodes: [&mut AudioProcess<'_>; NODES] = [
            one,
            two,
            three,
            four,
            &mut mixer,
            &mut reverb,
            &mut delay,
            &mut inserts,
            &mut master,
        ];
        let ports = catalog(&nodes);
        let programs = Programs::decode().expect("built-in routing");
        let mut events = [const { RoutedEvents::new() }; CHANNELS];
        let mut instrument = programs
            .bind(&mut nodes, &mut events, rate, kernels)
            .expect("actual native ports match the program");
        let mut applied = Snapshot::default();
        for (half_gain, first_frame) in [(false, 256), (true, 512)] {
            instrument.set_half_gain(half_gain).expect("apply route");
            applied.publish(&Navigation::INITIAL.rack, half_gain, first_frame);
            let mut client = Client::new(Loopback {
                responder: Responder::new(ports),
                snapshot: applied,
                received: VecDeque::new(),
            });
            let graph = client.graph(Duration::from_secs(1)).expect("live graph");
            assert_eq!(graph.session, 9);
            assert_eq!(graph.first_frame, first_frame);
            assert_eq!(graph.program, routing(half_gain).code);
            assert_eq!(
                graph
                    .nodes
                    .iter()
                    .map(|node| node.alias.as_str())
                    .collect::<Vec<_>>(),
                [
                    "tb303_1", "tb303_2", "tr808_1", "tr909_1", "mixer", "reverb", "delay",
                    "inserts", "master"
                ]
            );
            for (i, node) in graph.nodes.iter().take(CHANNELS).enumerate() {
                assert_eq!(
                    usize::from(node.midi_channel.expect("MIDI input").index()),
                    i
                );
                assert_eq!(node.inlets, [PortKind::Message]);
                assert_eq!(
                    node.outlets,
                    [PortKind::Signal, PortKind::Signal, PortKind::Message]
                );
            }
            let edges = graph.connections().expect("reconstructed signal graph");
            assert_eq!(edges.len(), if half_gain { 26 } else { 24 });
            let connected = |source, destination| {
                edges
                    .iter()
                    .any(|edge| edge.source == source && edge.destination == destination)
            };
            for (source, destination) in [
                ("tb303_1.out0", "inserts.in0"),
                ("tb303_1.out1", "master.in3"),
                ("tb303_2.out0", "inserts.in2"),
                ("inserts.out0", "mixer.in0"),
                ("mixer.out1", "reverb.in0"),
                ("mixer.out2", "delay.in0"),
                ("reverb.out0", "master.in1"),
                ("delay.out0", "master.in2"),
                ("inserts.out4", "master.in7"),
            ] {
                assert!(connected(source, destination), "{source} to {destination}");
            }
            if half_gain {
                assert_eq!(graph.outputs, [21, 22]);
                assert!(connected("master.out0", "@gain9(64/128).in0"));
                assert!(connected("@gain9(64/128).out0", "output0"));
                assert!(connected("@gain10(64/128).out0", "output1"));
            } else {
                assert_eq!(graph.outputs, [19, 20]);
                assert!(connected("master.out0", "output0"));
                assert!(connected("master.out1", "output1"));
            }
        }
    }

    #[test]
    fn revisions_track_assignments_and_routing_not_repeated_audio_blocks() {
        let mut current = snapshot();
        current.publish(&Navigation::INITIAL.rack, false, 384);
        assert_eq!((current.revision, current.first_frame), (1, 256));
        current.publish(&Navigation::INITIAL.rack, true, 512);
        assert_eq!((current.revision, current.first_frame), (2, 512));
        let mut rack = Navigation::INITIAL.rack;
        assert!(rack.replace(Channel::One, Part::Tr909));
        current.publish(&rack, true, 640);
        assert_eq!((current.revision, current.first_frame), (3, 640));
    }

    #[test]
    fn cold_queries_and_overlapping_queries_have_explicit_errors() {
        let mut target = Responder::new([Ports::default(); NODES]);
        query(&mut target, Snapshot::default(), 1);
        let mut scratch = [0; MAX_PAYLOAD];
        assert_eq!(
            decode(&drain(&mut target)[0], &mut scratch),
            Ok((1, Message::Error(ErrorCode::NotReady)))
        );
        query(&mut target, snapshot(), 2);
        query(&mut target, snapshot(), 3);
        let records = drain(&mut target);
        assert_eq!(
            decode(records.last().expect("error"), &mut scratch),
            Ok((3, Message::Error(ErrorCode::Busy)))
        );
    }

    #[test]
    fn reconnect_discards_an_unfinished_reply_and_parser_recovers() {
        let mut target = Responder::new([Ports::default(); NODES]);
        query(&mut target, snapshot(), 1);
        assert_eq!(target.packets(&mut [[0; 4]; 1]), 1);
        target.sent(1);
        assert!(target.frame_open());
        target.reset();
        assert!(!target.pending());
        target.receive([4, 0xf0, 0x7d, b'W'], snapshot(), 7);
        target.receive([4, b'G', 1, 1], snapshot(), 7);
        for _ in 0..MAX_FRAME {
            target.receive([4, 0, 0, 0], snapshot(), 7);
        }
        target.receive([7, 0, 0, 0xf7], snapshot(), 7);
        target.receive([7, 0xf0, 0x7d, 0xf7], snapshot(), 7); // Existing log request.
        assert!(!target.pending());
        query(&mut target, snapshot(), 2);
        assert!(!drain(&mut target).is_empty());
    }

    #[test]
    fn replacing_the_first_bass_keeps_the_second_bass_address_and_legacy_queries() {
        let mut rack = Navigation::INITIAL.rack;
        assert!(rack.replace(Channel::One, Part::Organ));
        assert!(rack.replace(Channel::One, Part::Bass));
        assert!(!rack.replace(Channel::One, Part::Bass));
        let applied = Applied {
            tracks: rack.tracks(),
            half_gain: false,
        };
        let ports = [Ports::default(); NODES];
        for (instance_names, expected) in [
            (true, ["tb303_3", "tb303_2", "tr808_1", "tr909_1"]),
            (false, ["tb303", "tb3032", "tr808", "tr909"]),
        ] {
            for (id, expected) in expected.into_iter().enumerate() {
                let mut alias = String::new();
                let id = u8::try_from(id).expect("four channels");
                let actual = node(id, &applied, instance_names, &ports, &mut alias);
                assert_eq!(actual.alias, expected);
                assert_eq!(actual.midi_channel, Some(id));
            }
        }
    }

    #[test]
    fn midi_start_restarts_stop_is_idempotent_and_save_blocks_both() {
        assert_eq!(
            TransportCommand::decode([15, 0xfa, 0, 0]),
            Some(TransportCommand::Start)
        );
        assert_eq!(
            TransportCommand::decode([15, 0xfc, 0, 0]),
            Some(TransportCommand::Stop)
        );
        assert_eq!(TransportCommand::decode([15, 0xfb, 0, 0]), None);
        assert_eq!(TransportCommand::decode([31, 0xfa, 0, 0]), None);
        let mut seq = Sequencer::INITIAL;
        TransportCommand::Start.apply(&mut seq);
        assert!(seq.transport.playing());
        let first = seq.transport;
        TransportCommand::Start.apply(&mut seq);
        assert!(seq.transport.playing());
        assert!(!seq.transport.same_run(first));
        seq.page = Some(SeqPage::Record);
        TransportCommand::Stop.apply(&mut seq);
        assert!(!seq.transport.playing());
        assert_eq!(seq.page, Some(SeqPage::Pattern));
        let stopped = seq;
        TransportCommand::Stop.apply(&mut seq);
        assert_eq!(seq, stopped);
        seq.save = SaveStatus::Saving;
        let saving = seq;
        TransportCommand::Start.apply(&mut seq);
        TransportCommand::Stop.apply(&mut seq);
        assert_eq!(seq, saving);
    }

    #[test]
    fn transport_keeps_the_latest_intent_until_its_owner_takes_it() {
        let mut inbox = TransportInbox::default();
        inbox.receive(TransportCommand::Start);
        assert_eq!(inbox.take(), None);
        inbox.connect(Some(7));
        for _ in 0..128 {
            inbox.receive(TransportCommand::Start);
        }
        inbox.receive(TransportCommand::Stop);
        inbox.connect(Some(7));
        assert_eq!(inbox.take(), Some(TransportCommand::Stop));
        assert_eq!(inbox.take(), None);
        inbox.receive(TransportCommand::Start);
        inbox.connect(Some(8));
        assert_eq!(inbox.take(), None);
        inbox.receive(TransportCommand::Start);
        inbox.connect(None);
        assert_eq!(inbox.take(), None);
    }
}
