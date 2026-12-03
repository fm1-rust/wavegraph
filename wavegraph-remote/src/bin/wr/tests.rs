extern crate alloc;

use super::*;
use alloc::collections::VecDeque;
use wavegraph_remote::protocol::{self, Message, NodeRef, SnapshotMeta};

#[derive(Default)]
struct MockTransport {
    sent: Vec<Vec<u8>>,
    replies: VecDeque<Vec<u8>>,
    graph_channels: VecDeque<u8>,
    fail_note_off: bool,
}

impl Transport for MockTransport {
    fn send(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.sent.push(bytes.to_vec());
        if self.fail_note_off && bytes.first().is_some_and(|status| status & 0xf0 == 0x80) {
            self.fail_note_off = false;
            return Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "test send failure",
            ));
        }
        if protocol::is_remote(bytes) {
            let mut scratch = [0; protocol::MAX_PAYLOAD];
            let (request, message) =
                protocol::decode(bytes, &mut scratch).map_err(io::Error::other)?;
            assert_eq!(message, Message::Query);
            let channel = self.graph_channels.pop_front().ok_or_else(|| {
                io::Error::new(io::ErrorKind::UnexpectedEof, "no test graph left")
            })?;
            for message in [
                Message::Begin {
                    meta: SnapshotMeta {
                        session: 1,
                        revision: 1,
                        first_frame: 0,
                        nodes: 1,
                        code_len: 5,
                    },
                    outputs: &[0],
                },
                Message::Node(NodeRef {
                    id: 0,
                    generation: 1,
                    alias: "bass",
                    kind: "wavegraph-303",
                    midi_channel: Some(channel),
                    inlets: &[1],
                    outlets: &[0],
                }),
                Message::Code {
                    offset: 0,
                    bytes: &[wavegraph_core::bytecode::VERSION, 1, 0, 0, 1],
                },
                Message::End,
            ] {
                let mut frame = [0; protocol::MAX_FRAME];
                let len =
                    protocol::encode(request, message, &mut frame).map_err(io::Error::other)?;
                self.replies.push_back(frame[..len].to_vec());
            }
        }
        Ok(())
    }

    fn receive(&mut self, _: Duration) -> io::Result<Vec<u8>> {
        self.replies
            .pop_front()
            .ok_or_else(|| io::Error::new(io::ErrorKind::TimedOut, "no test reply"))
    }
}

fn session(transport: MockTransport) -> io::Result<Session<MockTransport>> {
    Ok(Session {
        client: Client::new(transport),
        channel: Channel::new(1)?,
        timeout: Duration::from_secs(1),
        held: Vec::new(),
    })
}

#[test]
fn repl_recovers_from_bad_input_and_releases_original_channels() -> io::Result<()> {
    let mut session = session(MockTransport::default())?;
    let input = &b"on 60\nchannel 2\non 64\ncc 74 128\ncc 74 90\noff 64\nquit\n"[..];
    let mut output = Vec::new();
    session.repl_stream(input, &mut output)?;
    session.release_notes()?;
    assert_eq!(
        session.client.into_transport().sent,
        vec![
            vec![0x90, 60, 100],
            vec![0x91, 64, 100],
            vec![0xb1, 74, 90],
            vec![0x81, 64, 64],
            vec![0x80, 60, 64],
        ],
    );
    assert!(
        String::from_utf8(output)
            .map_err(io::Error::other)?
            .contains("128")
    );
    Ok(())
}

#[test]
fn panic_is_scoped_to_the_selected_channel() -> io::Result<()> {
    let mut session = session(MockTransport::default())?;
    let input = &b"on 60\nchannel 2\non 64\npanic\n"[..];
    session.repl_stream(input, &mut Vec::new())?;
    session.release_notes()?;
    assert_eq!(
        session.client.into_transport().sent,
        vec![
            vec![0x90, 60, 100],
            vec![0x91, 64, 100],
            vec![0xb1, 123, 0],
            vec![0x80, 60, 64],
        ],
    );
    Ok(())
}

#[test]
fn a_control_only_session_does_not_stop_other_notes_on_exit() -> io::Result<()> {
    let mut session = session(MockTransport::default())?;
    let input = &b"cc 74 42\nquit\n"[..];
    let mut output = Vec::new();
    session.repl_stream(input, &mut output)?;
    assert!(output.is_empty());
    session.release_notes()?;
    assert_eq!(
        session.client.into_transport().sent,
        vec![vec![0xb0, 74, 42]]
    );
    Ok(())
}

#[test]
fn audition_reports_a_failed_note_off_and_keeps_it_for_shutdown() -> io::Result<()> {
    let mut session = session(MockTransport {
        fail_note_off: true,
        ..MockTransport::default()
    })?;
    let result = session.execute(
        Command::Note {
            number: 60,
            velocity: 100,
            duration_ms: 1,
        },
        &mut Vec::new(),
    );
    assert_eq!(
        result.err().map(|error| error.kind()),
        Some(io::ErrorKind::BrokenPipe)
    );
    session.release_notes()?;
    assert_eq!(
        session.client.into_transport().sent,
        vec![vec![0x90, 60, 100], vec![0x80, 60, 64], vec![0x80, 60, 64]],
    );
    Ok(())
}

#[test]
fn alias_selection_queries_the_live_channel_each_time() -> io::Result<()> {
    let mut session = session(MockTransport {
        graph_channels: VecDeque::from([2, 1]),
        ..MockTransport::default()
    })?;
    let input = &b"select bass\non 60\nselect bass\non 64\nquit\n"[..];
    session.repl_stream(input, &mut Vec::new())?;
    session.release_notes()?;
    let transport = session.client.into_transport();
    assert!(transport.graph_channels.is_empty());
    let musical: Vec<_> = transport
        .sent
        .into_iter()
        .filter(|bytes| !protocol::is_remote(bytes))
        .collect();
    assert_eq!(
        musical,
        vec![
            vec![0x92, 60, 100],
            vec![0x91, 64, 100],
            vec![0x81, 64, 64],
            vec![0x82, 60, 64]
        ],
    );
    Ok(())
}
