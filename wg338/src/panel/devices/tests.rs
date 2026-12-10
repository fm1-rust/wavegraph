use super::*;
use crate::panel::Panel;
use wavegraph::{Host, OutputMode, RACK_3389};

fn bounds(panel: &Panel, action: Action) -> Bounds {
    panel
        .devices
        .widgets
        .controls()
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
        .replace("mixer.", "sum.");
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
    assert_eq!(Group::Insert(0, 0).node(&editor, rack), Some(strip));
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
fn a_wider_master_tray_repositions_its_output_fader_and_navigation()
-> Result<(), Box<dyn core::error::Error>> {
    let (host, mut editor) = Host::start_with_editor(RACK_3389, 122, OutputMode::Headless)?;
    let mut panel = Panel::new(&editor)?;
    let master = panel.layout.master_fx();
    assert!(panel.devices.master_open());
    let output = Action::Field(Group::Master(4), 0);
    let original = bounds(&panel, output);
    let width = panel.layout.width;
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
    let mixer = bounds(&panel, Action::Page(Page::Sends));
    assert!(mixer.x >= 0. && mixer.x < 132.);
    click(&mut panel, &mut editor, mixer);
    assert_eq!(panel.devices.page, Some(Page::Sends));
    let close = panel.layout.master_fx();
    assert!(close.x > panel.layout.width);
    click(&mut panel, &mut editor, close);
    assert!(!panel.devices.open());
    assert!(panel.shell_contains(wide.x, wide.y));
    assert!(!panel.press(wide.x + 2., wide.y + 12., false, &mut editor));
    assert_eq!(panel.devices.rack.master[4], Device::Output(128));
    panel.set_shell_size(width, height);
    click(&mut panel, &mut editor, master);
    assert_eq!(bounds(&panel, output), original);
    host.shutdown()?;
    Ok(())
}

#[test]
fn master_and_909_edit_the_same_send_and_rejected_edits_keep_the_last_value()
-> Result<(), Box<dyn core::error::Error>> {
    let (host, mut editor) = Host::start_with_editor(RACK_3389, 122, OutputMode::Headless)?;
    let mut panel = Panel::new(&editor)?;
    let output = bounds(&panel, Action::Field(Group::Master(4), 0));
    panel.press(output.x + 4., output.y + 15., false, &mut editor);
    assert_eq!(panel.devices.rack.master[4], Device::Output(0));
    panel.drag(output.x + output.width, output.y, false, &mut editor);
    panel.release();
    assert_eq!(panel.devices.rack.master[4], Device::Output(128));
    activate(&mut panel, &mut editor, Action::Page(Page::Sends));
    let level = Group::Level(3);
    activate(&mut panel, &mut editor, Action::Toggle(level));
    assert_eq!(panel.devices.level(3), (96, false));
    let faceplate = panel.layout.fader(3);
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
            .controls()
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
        panel
            .track_knobs(3)
            .nth(2)
            .expect("909 delay knob")
            .midi_value(),
        127
    );
    let (x, y) = panel.layout.knob_center(3, 2);
    panel.press(x, y, false, &mut editor);
    panel.drag(x, y + 127., false, &mut editor);
    panel.release();
    assert_eq!(panel.devices.rack.channels[3].sends, Device::Sends([0, 0]));
    assert_eq!(
        panel
            .devices
            .widgets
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
    let toggle = panel.layout.fold_button(2);
    click(&mut panel, &mut editor, toggle);
    let fx = panel.layout.channel_fx(2);
    click(&mut panel, &mut editor, fx);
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

    activate(
        &mut panel,
        &mut editor,
        Action::Page(Page::Beat(2, Beat::Echo)),
    );
    activate(
        &mut panel,
        &mut editor,
        Action::Page(Page::Beat(2, Beat::Filter)),
    );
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
    for view in [crate::panel::RackView::STRIPS, crate::panel::RackView::FULL] {
        panel.set_view(view);
        let (w, h) = (panel.layout.width, panel.layout.height);
        for (action, b, _) in panel.devices.widgets.controls() {
            assert!(
                b.x >= 0.
                    && b.x + b.width <= w
                    && b.y >= panel.layout.footer_top
                    && b.y + b.height <= h
            );
            assert_eq!(
                panel
                    .devices
                    .widgets
                    .hit(b.x + b.width * 0.5, b.y + b.height * 0.5)
                    .map(|(a, _, _)| a),
                Some(action)
            );
        }
    }
    let fx = panel.layout.channel_fx(2);
    click(&mut panel, &mut editor, fx);
    assert!(!panel.devices.open());
    click(&mut panel, &mut editor, fx);
    assert!(panel.layout.collapsed(2));
    assert_eq!(panel.devices.rack.channels[2].filter, original);
    host.shutdown()?;
    Ok(())
}
