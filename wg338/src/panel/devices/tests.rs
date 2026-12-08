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
fn a_wider_master_tray_repositions_its_output_fader_and_navigation()
-> Result<(), Box<dyn core::error::Error>> {
    let (host, mut editor) = Host::start_with_editor(RACK_3389, 122, OutputMode::Headless)?;
    let mut panel = Panel::new(&editor)?;
    let master = panel.layout.master_fx();
    click(&mut panel, &mut editor, master);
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
    let master = panel.layout.master_fx();
    click(&mut panel, &mut editor, master);
    let output = bounds(&panel, Action::Field(Group::Master(4), 0));
    panel.press(output.x + 4., output.y + 15., false, &mut editor);
    assert_eq!(panel.devices.rack.master[4], Device::Output(0));
    panel.drag(output.x + output.width, output.y, false, &mut editor);
    panel.release();
    assert_eq!(panel.devices.rack.master[4], Device::Output(128));
    activate(&mut panel, &mut editor, Action::Page(Page::Sends));
    let level = Group::Level(3);
    activate(&mut panel, &mut editor, Action::Toggle(level));
    assert_eq!(panel.devices.level(3), (80, false));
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
        panel.track_knobs(3).nth(2).expect("909 delay knob").value,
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
