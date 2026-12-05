//! Wire tests also run when the library is built without `std`.

use wavegraph_remote::protocol::{
    self, ErrorCode, MAX_FRAME, MAX_PAYLOAD, Message, NodeRef, ProtocolError, SnapshotMeta,
};

fn encoded(request: u32, message: Message<'_>) -> Vec<u8> {
    let mut frame = [0; MAX_FRAME];
    let len = protocol::encode(request, message, &mut frame).expect("valid record");
    frame[..len].to_vec()
}

#[test]
fn records_round_trip_all_field_widths_without_midi_status_bytes() {
    let program: Vec<u8> = (128..206).collect();
    let messages = [
        Message::Query,
        Message::Begin {
            meta: SnapshotMeta {
                session: u32::MAX,
                revision: 0x80_ff_7f_00,
                first_frame: u64::MAX,
                nodes: 255,
                code_len: 4096,
            },
            outputs: &[0, 127, 128, 255],
        },
        Message::Node(NodeRef {
            id: 255,
            generation: u32::MAX,
            alias: "tb303",
            kind: "wavegraph-303",
            midi_channel: Some(15),
            inlets: &[1, 0],
            outlets: &[0, 1],
        }),
        Message::Code {
            offset: u16::MAX,
            bytes: &program,
        },
        Message::End,
        Message::Error(ErrorCode::Busy),
        Message::Error(ErrorCode::NotReady),
        Message::Error(ErrorCode::Unsupported),
    ];
    for request in [0, 127, 128, u32::MAX] {
        for message in messages {
            let frame = encoded(request, message);
            assert_eq!(frame.first(), Some(&0xf0));
            assert_eq!(frame.last(), Some(&0xf7));
            assert!(
                frame[1..]
                    .split_last()
                    .expect("terminator")
                    .1
                    .iter()
                    .all(|b| *b < 128)
            );
            let mut scratch = [0; MAX_PAYLOAD];
            assert_eq!(
                protocol::decode(&frame, &mut scratch),
                Ok((request, message))
            );
        }
    }
}

#[test]
fn malformed_headers_and_truncated_records_are_rejected() {
    let frame = encoded(
        42,
        Message::Node(NodeRef {
            id: 0,
            generation: 7,
            alias: "organ",
            kind: "wavegraph-organ",
            midi_channel: Some(1),
            inlets: &[1],
            outlets: &[0],
        }),
    );
    let mut scratch = [0; MAX_PAYLOAD];
    for length in 0..frame.len() {
        assert!(protocol::decode(&frame[..length], &mut scratch).is_err());
    }
    for (index, value) in [(0, 0), (1, 0), (4, 2), (5, 127), (6, 128), (10, 16)] {
        let mut bad = frame.clone();
        bad[index] = value;
        assert!(protocol::decode(&bad, &mut scratch).is_err());
    }
    let mut trailing = frame;
    trailing.push(0);
    assert!(protocol::decode(&trailing, &mut scratch).is_err());
}

#[test]
fn packing_requires_canonical_masks_and_consumes_the_whole_payload() {
    let mut scratch = [0; MAX_PAYLOAD];
    let mut bad = encoded(4, Message::Error(ErrorCode::Busy));
    // Only one data byte follows the final mask, so bit 1 is unused.
    bad[11] = 2;
    assert!(protocol::decode(&bad, &mut scratch).is_err());
    let mut bad = encoded(4, Message::Query);
    bad.insert(11, 0); // A mask without data is invalid.
    assert!(protocol::decode(&bad, &mut scratch).is_err());
    bad.insert(12, 0); // Query has no payload, even if packing is valid.
    assert!(protocol::decode(&bad, &mut scratch).is_err());
}

#[test]
fn capacity_and_field_limits_are_checked_before_use() {
    let mut frame = [0; MAX_FRAME];
    assert_eq!(
        protocol::encode(1, Message::Query, &mut []),
        Err(ProtocolError::Capacity)
    );
    assert_eq!(
        protocol::encode(
            1,
            Message::Code {
                offset: 0,
                bytes: &[0; MAX_PAYLOAD]
            },
            &mut frame
        ),
        Err(ProtocolError::Capacity)
    );
    let mut node = NodeRef {
        id: 0,
        generation: 0,
        alias: "tb303",
        kind: "wavegraph-303",
        midi_channel: None,
        inlets: &[1],
        outlets: &[0],
    };
    for alias in ["", "303", "two words", "tb/303", "é"] {
        node.alias = alias;
        assert_eq!(
            protocol::encode(1, Message::Node(node), &mut frame),
            Err(ProtocolError::Value)
        );
    }
    node.alias = "tb303";
    node.midi_channel = Some(16);
    assert_eq!(
        protocol::encode(1, Message::Node(node), &mut frame),
        Err(ProtocolError::Value)
    );
    node.midi_channel = None;
    node.inlets = &[2];
    assert_eq!(
        protocol::encode(1, Message::Node(node), &mut frame),
        Err(ProtocolError::Value)
    );
    let bytes = encoded(
        1,
        Message::Code {
            offset: 0,
            bytes: &[255],
        },
    );
    assert_eq!(
        protocol::decode(&bytes, &mut [0; 1]),
        Err(ProtocolError::Capacity)
    );
}

#[test]
fn correlation_can_be_read_before_a_foreign_versions_payload() {
    let mut frame = encoded(0xdead_beef, Message::Query);
    frame[4] = 2;
    assert_eq!(protocol::request_id(&frame), Ok(0xdead_beef));
    assert_eq!(
        protocol::decode(&frame, &mut [0; MAX_PAYLOAD]),
        Err(ProtocolError::Version)
    );
}

#[test]
fn shutdown_requires_a_complete_v1_record_without_a_payload() {
    let frame = protocol::shutdown(u32::MAX);
    assert_eq!(
        frame,
        [0xf0, 0x7d, b'W', b'G', 1, 7, 127, 127, 127, 127, 15, 0xf7]
    );
    assert!(protocol::is_shutdown(&frame));
    for (index, value) in [(0, 0), (4, 2), (5, 1), (6, 128), (10, 16), (11, 0)] {
        let mut bad = frame;
        bad[index] = value;
        assert!(!protocol::is_shutdown(&bad));
    }
    assert!(!protocol::is_shutdown(&frame[..11]));
    let mut extra = frame.to_vec();
    extra.insert(11, 0);
    assert!(!protocol::is_shutdown(&extra));
}
