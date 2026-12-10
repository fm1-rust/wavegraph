//! Exercise live note ownership, route changes and missed audio spans.
use wavegraph_arp::{Config, Destination, NoteLane, NoteSource};
use wavegraph_core::{
    Event,
    midi::{MidiMessage, Note},
};

type Routed = (u8, Event<MidiMessage>);

const FIRST: Destination<u8> = Destination {
    target: 1,
    transpose: 12,
};

fn note(key: u8) -> MidiMessage {
    MidiMessage::On(Note {
        number: key,
        velocity: 90,
    })
}

fn event(target: u8, frame: usize, message: MidiMessage) -> Routed {
    (
        target,
        Event {
            frame,
            port: 0,
            message,
        },
    )
}

#[test]
fn held_or_latched_chords_own_the_lane_only_in_arp_mode() {
    let mut lane = NoteLane::new(48_000, 1).expect("test clock");
    let select = |lane: &mut NoteLane<_>, arp, direct| {
        lane.select(arp, direct, |_, _| Ok::<_, ()>(()))
            .expect("infallible sink")
    };
    assert_eq!(select(&mut lane, None, true), NoteSource::Live);
    assert_eq!(select(&mut lane, None, false), NoteSource::Clip);
    assert_eq!(select(&mut lane, Some(FIRST), true), NoteSource::Clip);
    lane.chord.input(note(60), true);
    lane.chord.input(MidiMessage::Off(60), true);
    assert_eq!(
        select(&mut lane, Some(FIRST), false),
        NoteSource::Arpeggiator
    );
    lane.chord.release_latch();
    assert_eq!(select(&mut lane, Some(FIRST), false), NoteSource::Clip);
}

#[test]
fn rejected_release_retries_the_old_assignment_and_transposed_pitch() -> Result<(), ()> {
    let mut lane = NoteLane::new(8_000, 1).ok_or(())?;
    lane.chord.input(note(122), false);
    lane.select(Some(FIRST), false, |_, _| Ok(()))?;
    let mut output = Vec::new();
    lane.render(Config::INITIAL, 120, 400, |t, e| {
        output.push((t, e));
        Ok(())
    })?;
    assert_eq!(output, [event(1, 0, note(127))]);
    let next = Destination {
        target: 2,
        transpose: -12,
    };
    assert_eq!(lane.select(Some(next), false, |_, _| Err(())), Err(()));
    assert_eq!(lane.sounding(), Some(127));
    lane.select(Some(next), false, |t, e| {
        output.push((t, e));
        Ok(())
    })?;
    lane.render(Config::INITIAL, 120, 400, |t, e| {
        output.push((t, e));
        Ok(())
    })?;
    assert_eq!(
        output[1..],
        [event(1, 0, MidiMessage::Off(127)), event(2, 0, note(110))]
    );
    assert_eq!(lane.sounding(), Some(110));
    Ok(())
}

#[test]
fn skipped_time_releases_once_and_preserves_the_next_arp_step() -> Result<(), ()> {
    let mut lane = NoteLane::new(8_000, 1).ok_or(())?;
    lane.chord.input(note(60), false);
    lane.chord.input(note(64), false);
    lane.select(Some(FIRST), false, |_, _| Ok(()))?;
    lane.render(Config::INITIAL, 120, 128, |_, _| Ok(()))?;
    assert_eq!(
        lane.skip(Config::INITIAL, 120, 500),
        Some(event(1, 0, MidiMessage::Off(72)))
    );
    assert_eq!(lane.skip(Config::INITIAL, 120, 100), None);
    assert_eq!(lane.sounding(), None);
    let mut output = Vec::new();
    lane.render(Config::INITIAL, 120, 512, |t, e| {
        output.push((t, e));
        Ok(())
    })?;
    assert_eq!(output, [event(1, 272, note(76))]);
    Ok(())
}
