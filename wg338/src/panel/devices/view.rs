//! Resolve the device tray once per layout or device selection. The cached
//! readouts and pointer positions can change without rebuilding the faceplate.
use super::*;
use crate::panel::{Canvas, TITLES, draw};
use wavegraph::telemetry::{DynamicsTap, Measurements};
use wavegraph_ui::{
    layout::{Growth, Slot, Track, arrange},
    palette::rack::{BACK, DELAY, DYNAMICS, EDGE, EQ, LEVEL, MUTED, PLATE, REVERB, TEXT},
};

pub(super) enum Widget {
    Section(Bounds, &'static str, u32),
    Button(Bounds, Action, String, bool, u32),
    Dial(Bounds, Group, usize, Field, String, u32),
    Reduction(Bounds, Group),
}

#[derive(Default)]
pub(super) struct Widgets(Vec<Widget>);

fn columns<const N: usize>(b: Bounds, weights: [u8; N]) -> [Bounds; N] {
    let spans: [Slot; N] = arrange(
        b.width,
        &weights.map(|weight| Track::flex(0, Growth::new(0, weight))),
        None,
    )
    .expect("nonempty device row with positive weights");
    spans.map(|s| Bounds::new(b.x + s.start, b.y, s.extent(), b.height))
}

fn header_button(b: Bounds, offset: f32, width: f32) -> Bounds {
    Bounds::new(b.x + b.width - offset - width - 6., b.y + 6., width, 20.)
}

impl Widgets {
    fn channel_mix(&mut self, b: Bounds, t: usize, channel: &model::Channel, label: &'static str) {
        self.section(b, label, LEVEL);
        let Device::Level { on, .. } = channel.level else {
            unreachable!()
        };
        self.button(
            header_button(b, 0., 36.),
            Action::Toggle(Group::Level(t)),
            if on { "ON" } else { "OFF" },
            on,
            LEVEL,
        );
        let [level, sends] = columns(b, [1, 2]);
        self.fields(level, Group::Level(t), channel.level, LEVEL);
        self.fields(sends, Group::Sends(t), channel.sends, REVERB);
    }
    fn section(&mut self, b: Bounds, label: &'static str, accent: u32) {
        self.0.push(Widget::Section(b, label, accent));
    }

    fn button(
        &mut self,
        b: Bounds,
        action: Action,
        label: impl Into<String>,
        active: bool,
        accent: u32,
    ) {
        self.0
            .push(Widget::Button(b, action, label.into(), active, accent));
    }

    fn fields(&mut self, b: Bounds, group: Group, mut device: Device, accent: u32) {
        let mut fields = [None; 5];
        let mut count = 0;
        device.fields(|f| {
            fields[count] = Some(f);
            count += 1;
            f.value
        });
        if count == 0 {
            return;
        }
        let width = (b.width - 12.) / count as f32;
        for (i, f) in fields.into_iter().flatten().enumerate() {
            // The second send feeds the same delay as the master return.
            let accent = if matches!(device, Device::Sends(_)) && i == 1 {
                DELAY
            } else {
                accent
            };
            let hit = Bounds::new(
                b.x + 6. + i as f32 * width,
                b.y + 30.,
                width,
                b.height - 33.,
            );
            self.0
                .push(Widget::Dial(hit, group, i, f, f.readout(), accent));
        }
    }

    fn device(
        &mut self,
        b: Bounds,
        group: Group,
        mut device: Device,
        label: &'static str,
        accent: u32,
    ) {
        self.section(b, label, accent);
        if let Some(&mut active) = device.enabled() {
            self.button(
                header_button(b, 0., 33.),
                Action::Toggle(group),
                if active { "ON" } else { "OFF" },
                active,
                accent,
            );
        }
        if let Device::Delay { beat, .. } = device {
            self.button(
                header_button(b, 38., 45.),
                Action::ClockMode,
                if beat { "BEAT" } else { "FREE" },
                beat,
                DELAY,
            );
        }
        let has_reduction = matches!(
            device,
            Device::Dynamics(..) | Device::Slot(Insert::Compressor { .. })
        );
        if let (Group::Insert(t, s), Device::Slot(insert)) = (group, device) {
            let x = b.x + 65.;
            let reserved = if has_reduction { 195. } else { 117. };
            self.button(
                Bounds::new(x, b.y + 6., (b.width - reserved).min(145.), 20.),
                Action::Type(t, s),
                format!("‹  {}  ›", TYPES[type_index(insert)].1),
                false,
                accent,
            );
        }
        if has_reduction {
            self.0.push(Widget::Reduction(
                Bounds::new(b.x + b.width - 119., b.y + 7., 73., 18.),
                group,
            ));
        }
        self.fields(b, group, device, accent);
    }

    pub fn build(&mut self, page: Option<Page>, rack: &mut Rack, layout: RackLayout) {
        self.0.clear();
        let Some(page) = page else { return };
        let area = layout.master_tray();
        let [nav, body] = arrange(
            area.width,
            &[Track::fixed(132), Track::flex(0, Growth::new(0, 1))],
            None,
        )
        .expect("minimum rack width fits device navigation");
        let nav = Bounds::new(area.x + nav.start, area.y, nav.extent(), area.height);
        let b = Bounds::new(area.x + body.start, area.y, body.extent(), area.height);
        let t = match page {
            Page::Inserts(t) | Page::Beat(t, _) => Some(t),
            _ => None,
        };
        self.section(nav, t.map_or("MASTER BUS", |i| TITLES[i]), LEVEL);
        let (one, two, labels) = t.map_or((Page::Master, Page::Sends, ["Devices", "Mixer"]), |i| {
            (
                Page::Inserts(i),
                Page::Beat(i, Beat::Echo),
                ["Inserts", "Beat FX"],
            )
        });
        for (row, (next, label)) in [(one, labels[0]), (two, labels[1])].into_iter().enumerate() {
            let active = next == page || matches!((next, page), (Page::Beat(..), Page::Beat(..)));
            self.button(
                Bounds::new(nav.x + 9., area.y + 33. + 33. * row as f32, 112., 26.),
                Action::Page(next),
                label,
                active,
                LEVEL,
            );
        }
        match page {
            Page::Master => {
                for (i, ((box_, label), accent)) in columns(b, [15, 23, 19, 30, 9])
                    .into_iter()
                    .zip(["REVERB", "DELAY", "3-BAND EQ", "DYNAMICS", "OUTPUT"])
                    .zip([REVERB, DELAY, EQ, DYNAMICS, LEVEL])
                    .enumerate()
                {
                    self.device(box_, Group::Master(i), rack.master[i], label, accent);
                }
            }
            Page::Sends => {
                for (i, box_) in columns(b, [1; 4]).into_iter().enumerate() {
                    self.channel_mix(box_, i, &rack.channels[i], TITLES[i]);
                }
            }
            Page::Inserts(t) => {
                let [a, b, sends] = columns(b, [4, 4, 2]);
                for (s, box_) in [a, b].into_iter().enumerate() {
                    self.device(
                        box_,
                        Group::Insert(t, s),
                        rack.channels[t].slots[s],
                        ["SLOT 1", "SLOT 2"][s],
                        if s == 0 { EQ } else { DYNAMICS },
                    );
                }
                self.channel_mix(sends, t, &rack.channels[t], "CHANNEL MIX");
            }
            Page::Beat(t, beat) => self.beat(b, rack, t, beat),
        }
    }

    fn beat(&mut self, b: Bounds, rack: &Rack, t: usize, beat: Beat) {
        let [pick, controls, pattern] = columns(b, [16, 43, 41]);
        self.section(pick, "BEAT FX", LEVEL);
        for (i, (fx, label)) in [
            (Beat::Echo, "Echo"),
            (Beat::Flanger, "Flanger"),
            (Beat::Filter, "Filter"),
            (Beat::Slicer, "Slicer"),
        ]
        .into_iter()
        .enumerate()
        {
            let w = (pick.width - 18.) * 0.5;
            self.button(
                Bounds::new(
                    pick.x + 6. + (i % 2) as f32 * w,
                    pick.y + 34. + 33. * (i / 2) as f32,
                    w - 3.,
                    26.,
                ),
                Action::Page(Page::Beat(t, fx)),
                label,
                beat == fx,
                LEVEL,
            );
        }
        let channel = &rack.channels[t];
        let index = match beat {
            Beat::Flanger => 0,
            Beat::Filter => 1,
            Beat::Slicer => 2,
            Beat::Echo => 0,
        };
        if beat == Beat::Echo {
            let [depth, shared] = columns(controls, [1, 4]);
            self.section(depth, "TRACK SEND", DELAY);
            let Device::Sends([_, level]) = channel.sends else {
                unreachable!()
            };
            let f = Field {
                name: "Depth",
                value: i16::from(level),
                min: 0,
                max: 128,
                unit: Unit::Gain,
            };
            self.0.push(Widget::Dial(
                Bounds::new(
                    depth.x + 6.,
                    depth.y + 30.,
                    depth.width - 12.,
                    depth.height - 33.,
                ),
                Group::Sends(t),
                1,
                f,
                f.readout(),
                DELAY,
            ));
            self.device(
                shared,
                Group::Master(1),
                rack.master[1],
                "SHARED DELAY",
                DELAY,
            );
        } else {
            let [clock, fx] = columns(controls, [1, 5]);
            self.device(clock, Group::Clock(t), channel.clock, "CLOCK", LEVEL);
            self.device(
                fx,
                Group::Beat(t, index),
                channel.beat[index],
                ["FLANGER", "PATTERN FILTER", "SLICER"][index],
                EQ,
            );
        }
        if beat == Beat::Flanger {
            self.device(
                pattern,
                Group::Sends(t),
                channel.sends,
                "POST-FADER SENDS",
                REVERB,
            );
            return;
        }
        let pattern_accent = if beat == Beat::Echo { DELAY } else { EQ };
        self.section(
            pattern,
            match beat {
                Beat::Echo => "ECHO SEND GATE",
                Beat::Filter => "FILTER TRIGGERS",
                _ => "SLICE PATTERN",
            },
            pattern_accent,
        );
        if beat == Beat::Echo {
            self.button(
                header_button(pattern, 0., 94.),
                Action::Input,
                if rack.echo_open {
                    "INPUT OPEN"
                } else {
                    "INPUT CLOSED"
                },
                rack.echo_open,
                DELAY,
            );
        } else if beat == Beat::Filter {
            let label = channel
                .preset
                .map_or("Patch rhythm", |n| FILTER_PATTERNS[n].name);
            let modified = channel
                .preset
                .is_some_and(|n| channel.filter != FILTER_PATTERNS[n].accents);
            self.button(
                header_button(pattern, 0., 112.),
                Action::FilterPreset(t),
                format!("{label}{}  ›", if modified { " *" } else { "" }),
                false,
                EQ,
            );
        }
        let w = (pattern.width - 12.) / 16.;
        for step in 0..16u8 {
            let active = match beat {
                Beat::Echo => channel.echo.active(step),
                Beat::Slicer => channel.slice.active(step),
                _ => channel.filter[usize::from(step)] != 0,
            };
            self.button(
                Bounds::new(
                    pattern.x + 6. + f32::from(step) * w,
                    pattern.y + 46.,
                    w - if step % 4 == 3 { 4. } else { 2. },
                    36.,
                ),
                Action::Step(t, beat, step),
                (step + 1).to_string(),
                active,
                pattern_accent,
            );
        }
    }

    pub fn controls(&self) -> impl Iterator<Item = (Action, Bounds, Option<Field>)> + '_ {
        self.0.iter().filter_map(|w| match w {
            Widget::Button(b, a, ..) => Some((*a, *b, None)),
            Widget::Dial(b, g, i, f, ..) => Some((Action::Field(*g, *i), *b, Some(*f))),
            _ => None,
        })
    }

    pub fn hit(&self, x: f32, y: f32) -> Option<(Action, Bounds, Option<Field>)> {
        self.controls().find(|(_, bounds, _)| bounds.contains(x, y))
    }

    pub fn update_field(&mut self, group: Group, index: usize, value: i16) -> bool {
        let mut visible = false;
        for w in &mut self.0 {
            if let Widget::Dial(_, g, i, f, readout, _) = w
                && (*g, *i) == (group, index)
            {
                f.value = value;
                *readout = f.readout();
                visible = true;
            }
        }
        visible
    }
}

impl Devices {
    pub(in crate::panel) fn draw(&self, c: &mut impl Canvas) {
        for w in &self.widgets.0 {
            match w {
                Widget::Section(b, label, accent) => {
                    c.rect(b.x, b.y, b.width, b.height, BACK);
                    c.rect(b.x + 2., b.y + 2., b.width - 4., b.height - 4., PLATE);
                    c.rect(b.x + 2., b.y + 2., b.width - 4., 2., *accent);
                    c.text(b.x + 8., b.y + 10., 12., label, TEXT);
                }
                Widget::Button(b, _, label, on, accent) => {
                    c.rect(
                        b.x,
                        b.y,
                        b.width,
                        b.height,
                        if *on { *accent } else { EDGE },
                    );
                    c.centered_text(
                        b.x + b.width * 0.5,
                        b.y + (b.height - 12.) * 0.5,
                        11.,
                        label,
                        if *on { BACK } else { TEXT },
                    );
                }
                Widget::Dial(b, _, _, f, _, _) => {
                    let x = b.x + b.width * 0.5;
                    match f.unit {
                        Unit::Volume => c.rect(b.x + 9., b.y + 18., b.width - 18., 3., BACK),
                        Unit::Choices(_) | Unit::Beats => {
                            c.rect(b.x + 2., b.y + 6., b.width - 4., 26., BACK);
                            c.text(b.x + 5., b.y + 11., 12., "‹", MUTED);
                            c.text(b.x + b.width - 10., b.y + 11., 12., "›", MUTED);
                        }
                        _ => {
                            c.circle(x, b.y + 19., 15., EDGE);
                            c.circle(x, b.y + 19., 13., BACK);
                        }
                    }
                    c.centered_text(x, b.y + 39., 11., f.name, MUTED);
                }
                Widget::Reduction(b, _) => {
                    c.text(b.x, b.y + 1., 10., "GR", MUTED);
                    c.rect(b.x + 18., b.y + 5., b.width - 21., 5., BACK);
                }
            }
        }
    }

    pub(in crate::panel) fn draw_values(&self, c: &mut impl Canvas) {
        for w in &self.widgets.0 {
            if let Widget::Dial(b, _, _, f, readout, accent) = w {
                let x = b.x + b.width * 0.5;
                let fraction = f32::from(f.value - f.min) / f32::from(f.max - f.min);
                match f.unit {
                    Unit::Volume => {
                        let w = fraction * (b.width - 18.);
                        c.rect(b.x + 9., b.y + 18., w, 3., *accent);
                        c.rect(b.x + 6. + w, b.y + 11., 6., 17., TEXT);
                    }
                    Unit::Choices(_) | Unit::Beats => {
                        c.centered_text(x, b.y + 11., 12., readout, *accent);
                        continue;
                    }
                    _ => draw::dial_pointer(c, x, b.y + 19., midi(fraction), *accent),
                }
                c.centered_text(x, b.y + 56., 13., readout, TEXT);
            }
        }
    }

    pub(in crate::panel) fn draw_reduction(
        &self,
        c: &mut impl Canvas,
        editor: &Editor,
        measurements: &Measurements,
    ) {
        for widget in &self.widgets.0 {
            if let Widget::Reduction(b, group) = widget {
                let Some(node) = editor.control().graph().node(group.alias()) else {
                    continue;
                };
                let tap = match *group {
                    Group::Master(_) => DynamicsTap::Master(node.id),
                    Group::Insert(_, slot) => DynamicsTap::Insert {
                        node: node.id,
                        slot: u8::try_from(slot).expect("two insert slots"),
                    },
                    _ => continue,
                };
                let Some(reduction) = measurements.reduction(tap) else {
                    continue;
                };
                let db = -20. * (1. - reduction.0).max(0.001).log10();
                let w = (b.width - 21.) * (db / 24.).clamp(0., 1.);
                c.rect(b.x + b.width - 3. - w, b.y + 5., w, 5., DYNAMICS);
            }
        }
    }
}
