//! Cross-host 303 control and preset transitions.

use wavegraph_303::{FactoryPreset, Message, Muffler, Parameter, Performance, Program, Tb303};
use wavegraph_core::parameter::{ManualPolicy, ParameterOwner};

#[test]
fn program_ccs_round_trip_and_address_the_same_native_value() {
    for p in Parameter::ALL {
        assert_eq!(Parameter::from_cc(p.cc()), Some(p));
        for value in 0..=127 {
            let mut program = Program::default();
            let change = p.message(value);
            assert_eq!(Parameter::from_message(change), Some(p));
            program.set(change);
            assert_eq!(program.message(p), change);
            assert_eq!(p.message(program.midi_value(p)), change, "{p:?} {value}");
            if p == Parameter::Cutoff {
                let hz = (62.5 * (7.0 * (f32::from(value) / 127.0)).exp2()).round_ties_even();
                assert_eq!(change, Message::CutoffHz(hz));
            }
        }
    }
}

#[test]
fn recall_restarts_the_muffler_crossfade_before_restoring_its_clip_owner() {
    let mut performance = Performance::new(Program::default()).expect("valid default program");
    let p = Parameter::Muffler;
    assert_eq!(
        performance.automate(p, 127),
        Some(Message::Muffler(Muffler::Two))
    );
    let mut switches = Vec::new();
    performance.recall(FactoryPreset::AcidHouse, |message| {
        if let Message::Muffler(mode) = message {
            switches.push(mode);
        }
    });
    assert_eq!(switches, [Muffler::Off, Muffler::Two]);
    assert_eq!(performance.owner(p), ParameterOwner::Clip);
}

#[test]
fn retained_panel_edit_is_restored_when_automation_releases() {
    let mut voice = Tb303::new(44_100.0);
    let mut performance = Performance::new(voice.program()).expect("valid voice program");
    let cutoff = Parameter::Cutoff;
    voice.apply(performance.automate(cutoff, 96).expect("clip owns cutoff"));
    assert_eq!(
        performance.manual(cutoff, 10, ManualPolicy::RetainBase),
        None
    );
    assert_eq!(performance.base().message(cutoff), cutoff.message(10));
    assert_eq!(performance.owner(cutoff), ParameterOwner::Clip);
    assert_eq!(performance.effective_program(), voice.program());
    performance.release_clip(|message| voice.apply(message));
    assert_eq!(voice.program().message(cutoff), cutoff.message(10));
    assert_eq!(voice.program(), *performance.base());
}

#[test]
fn recall_preserves_independent_owners_until_the_clip_boundary() {
    let mut performance = Performance::new(Program::default()).expect("valid default program");
    let mut voice = Tb303::new(44_100.0);
    let cutoff = Parameter::Cutoff;
    let resonance = Parameter::Resonance;
    voice.apply(
        performance
            .manual(cutoff, 25, ManualPolicy::TakeOver)
            .expect("takeover"),
    );
    assert_eq!(performance.automate(cutoff, 90), None);
    voice.apply(
        performance
            .automate(resonance, 14)
            .expect("clip still owns resonance"),
    );

    performance.recall(FactoryPreset::AcidHouse, |message| voice.apply(message));
    assert_eq!(performance.owner(cutoff), ParameterOwner::Manual);
    assert_eq!(performance.owner(resonance), ParameterOwner::Clip);
    assert_eq!(performance.effective_program(), voice.program());
    assert_eq!(voice.program().message(cutoff), Message::CutoffHz(315.0));
    assert_eq!(voice.program().message(resonance), resonance.message(14));
    assert_eq!(performance.automate(cutoff, 0), None);

    performance.release_clip(|message| voice.apply(message));
    assert_eq!(voice.program(), Program::from(FactoryPreset::AcidHouse));
    assert_eq!(performance.owner(cutoff), ParameterOwner::Program);
    assert_eq!(performance.owner(resonance), ParameterOwner::Program);
    assert_eq!(performance.automate(cutoff, 0), Some(cutoff.message(0)));
}

#[test]
fn invalid_midi_values_leave_program_and_ownership_unchanged() {
    let mut performance = Performance::new(Program::default()).expect("valid default program");
    let before = performance;
    assert_eq!(performance.automate(Parameter::Cutoff, 200), None);
    assert_eq!(
        performance.manual(Parameter::Cutoff, 255, ManualPolicy::TakeOver),
        None
    );
    assert_eq!(performance, before);
}

#[test]
fn native_edits_and_user_programs_retain_their_exact_values() {
    let mut performance = Performance::new(Program::default()).expect("valid default program");
    let cutoff = Parameter::Cutoff;
    let native = Message::CutoffHz(315.375);
    performance.automate(cutoff, 127).expect("clip");
    assert_eq!(performance.edit(native, ManualPolicy::RetainBase), None);
    assert_eq!(performance.effective(cutoff), cutoff.message(127));
    assert_eq!(performance.release(cutoff), Some(native));

    performance.automate(cutoff, 120).expect("clip");
    let recalled = Program {
        cutoff_hz: 500.125,
        ..Program::default()
    };
    let mut voice = Tb303::new(44_100.0);
    assert!(performance.recall_program(recalled, |m| voice.apply(m)));
    assert_eq!(performance.base(), &recalled);
    assert_eq!(voice.program(), performance.effective_program());
    assert_eq!(performance.release(cutoff), Some(recalled.message(cutoff)));
}

#[test]
fn invalid_native_edits_and_recalls_preserve_owners() {
    let mut performance = Performance::new(Program::default()).expect("valid default program");
    performance.automate(Parameter::Cutoff, 76).expect("clip");
    let before = performance;
    for message in [
        Message::CutoffHz(f32::NAN),
        Message::Reset,
        Message::AttackSeconds(-0.5),
    ] {
        assert!(Parameter::from_message(message).is_none());
        assert_eq!(performance.edit(message, ManualPolicy::TakeOver), None);
    }
    let invalid = Program {
        resonance: f32::INFINITY,
        ..FactoryPreset::DevilDrive.into()
    };
    let mut sent = false;
    assert!(Performance::new(invalid).is_none());
    assert!(!performance.recall_program(invalid, |_| sent = true));
    assert!(!sent);
    assert_eq!(performance, before);
}
