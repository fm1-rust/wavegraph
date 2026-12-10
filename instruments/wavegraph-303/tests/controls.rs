//! The rack and encoder presentations of the 303 cutoff control.
#![cfg(feature = "ui")]

use wavegraph_303::{
    Message, Parameter,
    ui::{
        cutoff::{self, Change, Drag, Gesture},
        encoder, rack,
    },
};

#[test]
fn fine_motion_preserves_the_native_value_and_the_captured_instance() -> Result<(), &'static str> {
    let (mut drag, begin) = Drag::begin("tb303_2", 707.25, 30.0).expect("valid capture");
    assert_eq!(begin.target.entity, "tb303_2");
    assert_eq!(begin.target.parameter, Parameter::Cutoff);
    assert_eq!(begin.gesture, Gesture::Begin);
    assert_eq!(drag.move_to(30.0, false), None);
    assert_eq!(drag.move_to(f32::NAN, false), None);
    let edit = drag.move_to(29.0, true).expect("one fine pixel");
    let Gesture::Change(change) = edit.gesture else {
        return Err("expected a live change");
    };
    assert_eq!(edit.target, begin.target);
    assert!((change.hz - (707.25 + 0.12 * (721.0 - 694.0))).abs() < 0.001);
    assert_eq!(change.message(), Message::CutoffHz(change.hz));
    let cancel = drag.cancel();
    assert_eq!(cancel.target, begin.target);
    assert_eq!(cancel.gesture, Gesture::Cancel);
    Ok(())
}

#[test]
fn encoder_and_pointer_agree_at_their_shared_frequencies() {
    for (index, &hz) in Parameter::MIDI_CUTOFF.iter().enumerate() {
        assert_eq!(
            cutoff::position(f32::from(hz)),
            f32::from(u8::try_from(index).expect("MIDI index"))
        );
    }
    let (mut drag, _) = Drag::begin(2, 500.0, 10.0).expect("500 Hz");
    let high = drag.move_to(-1024.0, false).expect("upper endpoint");
    assert_eq!(high.gesture, Gesture::Change(Change::from_encoder(42)));
    assert!(drag.move_to(-1025.0, false).is_none());
    assert!(drag.move_to(-1024.0, true).is_some());
    assert!(Drag::begin(2, f32::NAN, 0.0).is_none());
}

#[test]
fn the_two_presentations_identify_cutoff_from_their_authored_geometry() {
    for layout in [
        rack::Layout::Folded,
        rack::Layout::Expanded { compact: 0.0 },
    ] {
        let dial = layout.dial((8.0, 24.0), 1).expect("cutoff dial");
        assert_eq!(dial.parameter, Parameter::Cutoff);
        assert!(dial.contains(dial.center.0, dial.center.1));
        assert!(!dial.contains(dial.center.0 + 22.0, dial.center.1));
        assert!(
            !layout
                .dial((8.0, 24.0), 0)
                .expect("tune")
                .contains(dial.center.0, dial.center.1)
        );
    }
    let cell = encoder::cells()
        .find(|cell| cell.encoder == Some(0))
        .expect("first direct encoder");
    assert_eq!(cell.knob.parameter(), Parameter::Cutoff);
    assert_eq!((cell.x, cell.y, cell.width), (40, 0, 40));
}
