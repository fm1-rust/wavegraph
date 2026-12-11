use super::*;
use crate::panel::Panel;
use wavegraph::{Host, OutputMode, RACK_3389};

fn bounds(panel: &Panel, action: Action) -> Bounds {
    panel
        .devices
        .widgets
        .iter()
        .flat_map(Widgets::controls)
        .find(|(a, _, _)| *a == action)
        .expect("visible control")
        .1
}

fn click(panel: &mut Panel, editor: &mut Editor, b: Bounds) {
    panel.press(b.x + b.width * 0.5, b.y + b.height * 0.5, false, editor);
    panel.release();
}

fn activate(panel: &mut Panel, editor: &mut Editor, action: Action) {
    let b = bounds(panel, action);
    click(panel, editor, b);
}

#[test]
fn remapped_track_keeps_its_mixer_controls_strip_and_meter()
-> Result<(), Box<dyn core::error::Error>> {
    use core::time::Duration;
    use std::time::Instant;
    use wavegraph::telemetry::SignalTap;
    // Move the first 303 from input A to C and exchange its wiring with the 808.
    // Renaming these nodes also exercises all lookups from the resolved binding.
    let patch = RACK_3389
        .replace("mixer.a", "mixer.temporary")
        .replace("mixer.c", "mixer.a")
        .replace("mixer.temporary", "mixer.c")
        .replace("strip1", "bass_strip")
        .replace("node mixer mixer4", "node sum mixer4")
        .replace("mixer.", "sum.")
        .replace(
            "verb reverb ch=10 wet=104 decay=90",
            "room reverb ch=10 wet=19 enabled=off",
        )
        .replace("verb.", "room.");
    let mixer = u8::try_from(
        wavegraph::compile(&patch)?
            .nodes
            .iter()
            .position(|n| n.alias == "sum")
            .expect("mixer"),
    )?;
    let dry = SignalTap::Outlet {
        node: mixer,
        port: 0,
    };
    let reverb = SignalTap::Outlet {
        node: mixer,
        port: 1,
    };
    let (host, editor) = Host::start_with_pattern_banks_and_taps(
        &patch,
        122,
        OutputMode::Headless,
        Vec::new(),
        vec![dry, reverb],
    )?;
    let mut panel = Panel::new(&editor)?;
    let strip = editor
        .control()
        .graph()
        .node("bass_strip")
        .expect("strip")
        .id;
    assert_eq!(
        panel.track_meter(0),
        SignalTap::Inlet {
            node: mixer,
            port: 2
        }
    );
    assert_eq!(panel.devices.level(0), (192, true));
    assert_eq!(panel.devices.level(2), (104, true));
    let rack = &panel.devices.rack;
    assert_eq!(rack.channels[0].sends, Device::Sends([12, 0]));
    assert_eq!(Group::Insert(0, 0).node(rack), Some(strip));
    let room = editor.control().graph().node("room").expect("reverb").id;
    assert_eq!(Group::Master(0).node(rack), Some(room));
    assert_eq!(
        rack.master[0],
        Device::Verb {
            decay: 90,
            wet: 19,
            on: false
        }
    );
    panel.devices.set_field(Group::Master(0), 1, 48, &editor)?;
    let Some(wavegraph::rack::EffectSettings::Reverb(initial)) = editor.initial_effect(room) else {
        return Err("missing initial reverb settings".into());
    };
    assert_eq!(initial.wet, 19);
    // Hold one note while stopped. The pre-fader tap keeps sounding through a
    // mute, so silence at an output cannot pass merely because the note ended.
    let input = panel.track_meter(0);
    let wait = |expect_dry, expect_reverb| {
        let start = Instant::now();
        loop {
            let playback = editor.playback();
            let sounds = |tap| {
                playback
                    .measurements
                    .peak(tap)
                    .is_some_and(|p| p.maximum() > 0.0)
            };
            if sounds(input) && sounds(dry) == expect_dry && sounds(reverb) == expect_reverb {
                break;
            }
            assert!(
                start.elapsed() < Duration::from_secs(3),
                "mixer outputs: expected dry={expect_dry}, reverb={expect_reverb}"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    editor.control().send(wavegraph::MidiCommand::NoteOn {
        channel: wavegraph::Channel::new(1)?,
        note: 48,
        velocity: 110,
    })?;
    wait(true, true);
    panel.devices.set_field(Group::Level(0), 0, 0, &editor)?;
    wait(false, false);
    panel.devices.set_field(Group::Level(0), 0, 192, &editor)?;
    wait(true, true);
    panel.devices.load_bass_preset(
        0,
        wavegraph_303::FactoryPreset::PumpPanel,
        &editor,
        panel.layout,
    )?;
    wait(true, false);
    assert_eq!(
        panel.devices.rack.channels[2].sends,
        Device::Sends([80, 104])
    );
    host.shutdown()?;
    Ok(())
}

#[test]
fn a_wider_master_tray_repositions_its_output_fader_and_keeps_the_mixer_visible()
-> Result<(), Box<dyn core::error::Error>> {
    let (host, mut editor) = Host::start_with_editor(RACK_3389, 122, OutputMode::Headless)?;
    let mut panel = Panel::new(&editor)?;
    let output = Action::Field(Group::Master(4), 0);
    let original = bounds(&panel, output);
    let level = Action::Field(Group::Level(1), 0);
    let original_level = bounds(&panel, level);
    let width = panel.layout.window_bounds().width;
    let height = panel.layout.height;
    panel.set_shell_size(width + 840., height);
    let wide = bounds(&panel, output);
    assert!(wide.width > original.width && wide.x > panel.layout.width);
    assert!(panel.shell_contains(wide.x, wide.y));
    panel.press(wide.x + 2., wide.y + 12., false, &mut editor);
    assert_eq!(panel.devices.rack.master[4], Device::Output(0));
    panel.drag(wide.x + wide.width, wide.y + 12., false, &mut editor);
    panel.release();
    assert_eq!(panel.devices.rack.master[4], Device::Output(128));
    let mixer = panel.layout.mixer(1);
    assert!(mixer.x >= panel.layout.width && mixer.y < wide.y);
    assert_eq!(mixer.height, panel.layout.row_height(1));
    let wide_level = bounds(&panel, level);
    assert_eq!(wide_level.width, original_level.width + 840.);
    let reverb = bounds(&panel, Action::Field(Group::Sends(1), 0));
    let delay = bounds(&panel, Action::Field(Group::Sends(1), 1));
    assert_eq!(reverb.x + reverb.width, delay.x);
    assert_eq!(delay.width, reverb.width);
    panel.press(
        wide_level.x + wide_level.width - 2.,
        wide_level.y + 5.,
        false,
        &mut editor,
    );
    panel.release();
    assert_eq!(panel.devices.level(1).0, 255);
    panel.set_shell_size(width, height);
    assert_eq!(bounds(&panel, output), original);
    assert_eq!(bounds(&panel, level), original_level);
    host.shutdown()?;
    Ok(())
}

#[test]
fn right_mixer_edits_the_bound_fader_and_send_and_preserves_rejected_edits()
-> Result<(), Box<dyn core::error::Error>> {
    let (host, mut editor) = Host::start_with_editor(RACK_3389, 122, OutputMode::Headless)?;
    let mut panel = Panel::new(&editor)?;
    let output = bounds(&panel, Action::Field(Group::Master(4), 0));
    panel.press(output.x + 4., output.y + 15., false, &mut editor);
    assert_eq!(panel.devices.rack.master[4], Device::Output(0));
    panel.drag(output.x + output.width, output.y, false, &mut editor);
    panel.release();
    assert_eq!(panel.devices.rack.master[4], Device::Output(128));
    let level = Group::Level(3);
    activate(&mut panel, &mut editor, Action::Toggle(level));
    assert_eq!(panel.devices.level(3), (96, false));
    let faceplate = bounds(&panel, Action::Field(level, 0));
    panel.press(
        faceplate.x + faceplate.width * 0.5,
        faceplate.y + 2.,
        false,
        &mut editor,
    );
    panel.release();
    assert_eq!(panel.devices.level(3), (128, false));
    assert_eq!(
        panel
            .devices
            .widgets
            .iter()
            .flat_map(Widgets::controls)
            .find(|(a, _, _)| *a == Action::Field(level, 0))
            .and_then(|(_, _, f)| f)
            .expect("mixer fader")
            .value,
        128
    );
    activate(&mut panel, &mut editor, Action::Toggle(level));
    assert_eq!(panel.devices.level(3), (128, true));
    let send = bounds(&panel, Action::Field(Group::Sends(3), 1));
    let x = send.x + send.width * 0.5;
    let y = send.y + 18.;
    assert!(!panel.press(x, y, false, &mut editor));
    assert!(!panel.drag(x, y - 128., false, &mut editor));
    panel.release();
    assert_eq!(
        panel.devices.rack.channels[3].sends,
        Device::Sends([0, 128])
    );
    panel.press(x, y, false, &mut editor);
    panel.drag(x, y + 128., false, &mut editor);
    panel.release();
    assert_eq!(panel.devices.rack.channels[3].sends, Device::Sends([0, 0]));
    assert_eq!(
        panel.devices.widgets[Area::Mixer(3).index()]
            .hit(send.x + 1., send.y + 2.)
            .and_then(|(_, _, v)| v)
            .expect("send readout")
            .value,
        0
    );

    host.shutdown()?;
    panel.press(send.x + 2., send.y + 12., false, &mut editor);
    panel.drag(send.x + 2., send.y - 128., false, &mut editor);
    assert!(panel.error.is_some());
    assert_eq!(panel.devices.rack.channels[3].sends, Device::Sends([0, 0]));
    Ok(())
}

#[test]
fn folded_tracks_keep_their_insert_chain_and_beat_edits_when_the_tray_closes()
-> Result<(), Box<dyn core::error::Error>> {
    let (host, mut editor) = Host::start_with_editor(RACK_3389, 122, OutputMode::Headless)?;
    let mut panel = Panel::new(&editor)?;
    let fx_button = |p: &Panel| {
        let b = p.artwork.channel_fx(2);
        p.layout
            .face_fit(2)
            .to_surface((b.x + 8.).into(), (b.y + 8.).into())
    };
    assert_eq!(panel.folded_effects(), [true; 4]);
    let (x, y) = fx_button(&panel);
    panel.press(x as f32, y as f32, false, &mut editor);
    assert_eq!(panel.folded_effects(), [true, true, false, true]);
    let toggle = panel.layout.fold_button(2);
    click(&mut panel, &mut editor, toggle);
    activate(&mut panel, &mut editor, Action::Type(2, 1));
    let slot = Group::Insert(2, 1);
    activate(&mut panel, &mut editor, Action::Field(slot, 0));
    activate(&mut panel, &mut editor, Action::Toggle(slot));
    assert!(matches!(
        panel.devices.rack.channels[2].slots,
        [
            Device::Slot(Insert::None),
            Device::Slot(Insert::Compressor {
                key: wavegraph::rack::Key::Key2,
                enabled: false,
                ..
            })
        ]
    ));

    activate(&mut panel, &mut editor, Action::FilterPreset(2));
    activate(&mut panel, &mut editor, Action::FilterPreset(2));
    let original = FILTER_PATTERNS[1].accents;
    let step = 2;
    assert!(original[step] > 0);
    activate(
        &mut panel,
        &mut editor,
        Action::Step(2, Beat::Filter, step as u8),
    );
    assert_eq!(panel.devices.rack.channels[2].filter[step], 0);
    activate(
        &mut panel,
        &mut editor,
        Action::Step(2, Beat::Filter, step as u8),
    );
    assert_eq!(panel.devices.rack.channels[2].filter, original);
    for area in Area::ALL {
        let region = area.bounds(panel.layout);
        for (action, b, _) in panel.devices.widgets[area.index()].controls() {
            let (x, y) = (b.x + b.width * 0.5, b.y + b.height * 0.5);
            assert!(
                region.contains(x, y),
                "{area:?} {action:?} {b:?} {region:?}"
            );
            assert_eq!(
                panel.devices.widgets[area.index()].hit(x, y).map(|v| v.0),
                Some(action)
            );
        }
    }
    let (x, y) = fx_button(&panel);
    panel.press(x as f32, y as f32, false, &mut editor);
    assert!(!panel.layout.fx_open(2));
    assert_eq!(
        panel.devices.widgets[Area::Gates(2).index()]
            .controls()
            .count(),
        0
    );
    assert_eq!(panel.folded_effects(), [true; 4]);
    assert!(bounds(&panel, Action::Field(Group::Sends(2), 1)).width > 0.);
    let (x, y) = fx_button(&panel);
    panel.press(x as f32, y as f32, false, &mut editor);
    assert!(panel.layout.collapsed(2));
    assert_eq!(panel.devices.rack.channels[2].filter, original);
    host.shutdown()?;
    Ok(())
}
