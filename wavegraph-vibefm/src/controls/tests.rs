//! Drive the panel through the same events delivered by the VIBE SDK.
use super::{BUTTON, Controls, ENCODER, Event, MIDI, NOTE, Page, TOUCH};
use wavegraph_303::Parameter;

fn emit(c: &mut Controls, kind: u8, id: u8, down: bool, midi: [u8; 3], value: f32) {
    c.event(&Event {
        kind,
        id,
        down: u8::from(down),
        midi,
        value,
    });
}

fn turn(c: &mut Controls, id: u8, delta: f32) {
    emit(c, ENCODER, id, false, [0; 3], delta);
}

fn button(c: &mut Controls, id: u8, down: bool) {
    emit(c, BUTTON, id, down, [0; 3], 0.);
}

fn finger(c: &mut Controls, phase: u8, x: u16, y: u16) {
    emit(
        c,
        TOUCH,
        phase,
        false,
        [0; 3],
        f32::from(y) * 512.0 + f32::from(x),
    );
}

#[test]
fn changing_focus_releases_the_live_audition_and_keeps_the_output_assignment() {
    let mut c = Controls::new();
    let [first, second] = crate::output::BASS_TRACKS;
    assert_eq!(c.settings.note_route.source(), None);
    button(&mut c, 0, true);
    emit(&mut c, NOTE, 48, true, [0, 0, 0], 1.);
    assert_eq!(c.settings.note_route.source(), Some(first));
    turn(&mut c, 4, 0.5);
    assert_eq!(c.channel, 0);
    turn(&mut c, 4, 0.5);
    assert_eq!(c.channel, 1);
    assert_eq!(c.settings.note_route.source(), Some(first));
    assert!(c.settings.notes[0].note.is_none());
    assert!(c.overlay > 0);
    emit(&mut c, NOTE, 60, true, [0, 0, 0], 1.);
    emit(&mut c, NOTE, 48, false, [0, 0, 0], 0.);
    assert_eq!(c.live_note().map(|n| n.0), Some(60));
    emit(&mut c, NOTE, 97, true, [0, 0, 0], 1.);
    assert_eq!(c.live_note().map(|n| n.0), Some(97));
    button(&mut c, 0, true);
    assert_eq!(c.settings.note_route.source(), Some(second));
    turn(&mut c, 4, 2.);
    assert_eq!(c.settings.note_route.source(), Some(second));
    button(&mut c, 0, true);
    assert_eq!(c.settings.note_route.source(), None);
}

#[test]
fn all_notes_off_respects_the_midi_source_and_channel() {
    let mut c = Controls::new();
    emit(&mut c, NOTE, 48, true, [0, 0, 0], 1.);
    emit(&mut c, NOTE, 48, true, [3, 2, 0], 0.5);
    emit(&mut c, MIDI, 0, false, [0xb4, 123, 0], 0.);
    assert_eq!(c.live_note(), Some((48, 64)));
    emit(&mut c, MIDI, 0, false, [0xb3, 123, 0], 0.);
    assert_eq!(c.live_note(), Some((48, 127)));
    emit(&mut c, NOTE, 48, false, [0, 0, 0], 0.);
    assert_eq!(c.live_note(), None);
}

#[test]
fn mixer_fader_drag_stays_on_its_channel_and_survives_mute() {
    let mut c = Controls::new();
    button(&mut c, 2, true);
    assert!(matches!(c.page, Page::Mix));
    finger(&mut c, 0, 45, 190);
    assert_eq!(c.settings.levels[0], 19);
    finger(&mut c, 1, 433, 175);
    assert_eq!(c.settings.levels, [34, 127, 127, 127]);
    finger(&mut c, 2, 433, 175);
    finger(&mut c, 0, 67, 264);
    assert_eq!(c.settings.muted, [true, false, false, false]);
    turn(&mut c, 0, -4.);
    button(&mut c, 3, true);
    assert_eq!(c.settings.levels[0], 30);
    assert!(!c.settings.muted[0]);
}

#[test]
fn resonance_drag_uses_the_captured_native_value_and_shift_fine_motion() {
    let mut c = Controls::new();
    let parameter = Parameter::Resonance;
    c.automation[0][parameter as usize] = 91;
    finger(&mut c, 0, 165, 106);
    finger(&mut c, 1, 25, 105);
    let value = |c: &Controls| c.settings.bass[0].program.resonance;
    assert!((value(&c) - 92.0 / 127.0).abs() < f32::EPSILON);
    button(&mut c, 6, true);
    finger(&mut c, 1, 25, 104);
    assert!((value(&c) - 92.12 / 127.0).abs() < f32::EPSILON);
    finger(&mut c, 2, 25, 104);
    turn(&mut c, 1, 1.0);
    assert_eq!(value(&c), 0.74);
}

#[test]
fn bass_switch_stops_and_second_encoder_row_edit_the_selected_voice() {
    let mut c = Controls::new();
    let other = c.settings.bass[1].program;
    button(&mut c, 4, true);
    assert_eq!(c.row[0], 1);
    turn(&mut c, 3, -127.);
    assert_eq!(
        c.settings.bass[0].program.midi_value(Parameter::Overdrive),
        0
    );
    finger(&mut c, 0, 311, 57);
    assert_eq!(c.row[0], 2);
    assert_eq!(
        c.settings.bass[0].program.midi_value(Parameter::Waveform),
        127
    );
    finger(&mut c, 0, 409, 57);
    assert_eq!(
        c.settings.bass[0].program.midi_value(Parameter::Muffler),
        64
    );
    turn(&mut c, 1, 1.);
    assert_eq!(
        c.settings.bass[0].program.midi_value(Parameter::Muffler),
        127
    );
    assert_eq!(c.settings.bass[1].program, other);
}

#[test]
fn drum_gain_captures_the_original_voice_and_stop_forgets_pending_strikes() {
    let mut c = Controls::new();
    turn(&mut c, 4, 3.);
    turn(&mut c, 5, 4.);
    turn(&mut c, 3, -7.);
    assert_eq!(c.settings.kits[1].levels, [64, 64, 64, 64, 57, 64]);
    finger(&mut c, 0, 187, 260);
    finger(&mut c, 1, 420, 240);
    finger(&mut c, 2, 420, 240);
    assert_eq!(c.settings.kits[1].levels, [64, 64, 127, 64, 57, 64]);
    turn(&mut c, 4, -1.);
    turn(&mut c, 5, 5.);
    button(&mut c, 6, true);
    turn(&mut c, 5, 12.);
    button(&mut c, 6, false);
    assert_eq!(c.settings.kits[0].levels, [64, 64, 64, 64, 64, 76]);
    button(&mut c, 4, true);
    emit(&mut c, NOTE, 36, true, [9, 1, 0], 1.);
    assert_eq!(c.settings.hits[0][0], (1, 127));
    assert_eq!(c.settings.hits[0][5], (1, 112));
    button(&mut c, 22, true);
    assert_eq!(c.settings.hits[0][0].1, 0);
    assert_eq!(c.settings.hits[0][5].1, 0);
    button(&mut c, 4, true);
    assert_eq!(c.settings.hits[0][5], (2, 112));
}

#[test]
fn factory_patterns_keep_independent_channels_and_slots() {
    let mut c = Controls::new();
    turn(&mut c, 4, 3.);
    button(&mut c, 5, true);
    assert!(matches!(c.page, Page::Seq));
    assert!(!c.settings.transport.playing());
    button(&mut c, 24, true);
    assert_eq!(c.settings.masks[3][0], 1);
    turn(&mut c, 6, 1.);
    assert_eq!(c.settings.slots, [0, 0, 0, 1]);
    assert_eq!(c.settings.masks[3][1], 0);
    turn(&mut c, 6, -1.);
    assert_eq!(c.settings.masks[3][0], 1);
    finger(&mut c, 0, 70, 120);
    assert_eq!(c.settings.masks[3][0], 0);
    button(&mut c, 23, true);
    assert!(c.settings.transport.playing());
    button(&mut c, 22, true);
    assert!(!c.settings.transport.playing());
}
