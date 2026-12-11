//! Resolve the device tray once per layout or device selection. The cached
//! readouts and pointer positions can change without rebuilding the faceplate.
use super::*;
use crate::panel::layout::MixerStrip;
use crate::panel::{Canvas, TITLES, draw};
use wavegraph::telemetry::{DynamicsTap, Measurements};
use wavegraph_ui::{
    layout::{Growth, Slot, Track, arrange},
    palette::rack::{BACK, DELAY, DYNAMICS, EDGE, EQ, LEVEL, MUTED, PLATE, REVERB, TEXT},
};

pub(super) enum Widget {
    Caption(Bounds, &'static str),
    Section(Bounds, &'static str, u32),
    Button(Bounds, Action, String, bool, u32),
    Dial(Bounds, Group, usize, Field, String, u32),
    Reduction(Bounds),
}

#[derive(Default)]
pub(super) struct Widgets {
    items: Vec<Widget>,
    pub(super) bounds: Option<Bounds>,
    meters: Vec<(Bounds, Group)>,
}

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

fn draw_level(c: &mut impl Canvas, b: Bounds, y: f32, thumb: f32, fraction: f32, accent: u32) {
    let left = b.x + 9.;
    let travel = b.width - 18.;
    c.rect(left, y - 1.5, travel, 3., BACK);
    c.rect(left, y - 1.5, fraction * travel, 3., accent);
    c.rect(
        left + fraction * travel - 2.5,
        y - thumb * 0.5,
        5.,
        thumb,
        TEXT,
    );
}

impl Widgets {
    // Retain labels and readouts when controls move or a channel strip reflows.
    pub(super) fn place(&mut self, area: Area, bounds: Bounds) -> bool {
        let Some(old) = self.bounds else {
            return false;
        };
        if old == bounds {
            return true;
        }
        if (old.width, old.height) != (bounds.width, bounds.height) {
            if matches!(area, Area::Mixer(_)) {
                self.place_mixer(bounds);
                self.bounds = Some(bounds);
                return true;
            }
            return false;
        }
        let shift = |b: &mut Bounds| {
            b.x += bounds.x - old.x;
            b.y += bounds.y - old.y;
        };
        for item in &mut self.items {
            let b = match item {
                Widget::Section(b, ..)
                | Widget::Caption(b, ..)
                | Widget::Button(b, ..)
                | Widget::Dial(b, ..)
                | Widget::Reduction(b) => b,
            };
            shift(b);
        }
        for (b, _) in &mut self.meters {
            shift(b);
        }
        self.bounds = Some(bounds);
        true
    }

    fn channel_mix(&mut self, b: Bounds, t: usize, channel: &model::Channel, label: &'static str) {
        self.section(b, label, LEVEL);
        let Device::Level { on, .. } = channel.level else {
            unreachable!()
        };
        self.button(
            b,
            Action::Toggle(Group::Level(t)),
            if on { "ON" } else { "OFF" },
            on,
            LEVEL,
        );
        self.fields(b, Group::Level(t), channel.level, LEVEL);
        self.fields(b, Group::Sends(t), channel.sends, REVERB);
        self.place_mixer(b);
    }

    fn place_mixer(&mut self, bounds: Bounds) {
        let strip = MixerStrip::new(bounds);
        for item in &mut self.items {
            match item {
                Widget::Section(b, ..) => *b = bounds,
                Widget::Button(b, ..) => *b = strip.enable,
                Widget::Dial(b, Group::Level(_), ..) => *b = strip.level,
                Widget::Dial(b, Group::Sends(_), index, ..) => *b = strip.sends[*index],
                _ => unreachable!("unexpected channel mixer widget"),
            }
        }
    }

    fn section(&mut self, b: Bounds, label: &'static str, accent: u32) {
        self.items.push(Widget::Section(b, label, accent));
    }

    fn button(
        &mut self,
        b: Bounds,
        action: Action,
        label: impl Into<String>,
        active: bool,
        accent: u32,
    ) {
        self.items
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
        let width = b.width / count as f32;
        for (i, f) in fields.into_iter().flatten().enumerate() {
            // The second send feeds the same delay as the master return.
            let accent = if matches!(device, Device::Sends(_)) && i == 1 {
                DELAY
            } else {
                accent
            };
            let hit = Bounds::new(b.x + i as f32 * width, b.y, width, b.height);
            self.items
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
            let reserved = if has_reduction { 191. } else { 110. };
            self.button(
                Bounds::new(x, b.y + 6., (b.width - reserved).min(145.), 20.),
                Action::Type(t, s),
                format!("‹  {}  ›", TYPES[type_index(insert)].1),
                false,
                accent,
            );
        }
        if has_reduction {
            let meter = Bounds::new(b.x + b.width - 119., b.y + 7., 73., 18.);
            self.meters.push((meter, group));
            self.items.push(Widget::Reduction(meter));
        }
        self.fields(
            Bounds::new(b.x + 6., b.y + 30., b.width - 12., b.height - 33.),
            group,
            device,
            accent,
        );
    }

    pub fn build(&mut self, area: Area, rack: &Rack, layout: RackLayout) {
        self.items.clear();
        self.meters.clear();
        let b = area.bounds(layout);
        self.bounds = Some(b);
        if b.height <= 0. {
            return;
        }
        match area {
            Area::Master => {
                self.items.push(Widget::Caption(
                    Bounds::new(b.x + 5., b.y - 4., 79., 14.),
                    "MASTER BUS",
                ));
                let b = Bounds::new(b.x, b.y + 15., b.width, b.height - 15.);
                for (i, ((part, label), accent)) in columns(b, [16, 23, 19, 30, 12])
                    .into_iter()
                    .zip(["REVERB", "DELAY", "3-BAND EQ", "DYNAMICS", "OUTPUT"])
                    .zip([REVERB, DELAY, EQ, DYNAMICS, LEVEL])
                    .enumerate()
                {
                    self.device(part, Group::Master(i), rack.master[i], label, accent);
                }
            }
            Area::Mixer(t) => self.channel_mix(b, t, &rack.channels[t], TITLES[t]),
            Area::Effects(t) => {
                let [one, two, clock, flanger, filter, slicer] = columns(b, [23, 23, 7, 16, 28, 9]);
                let channel = &rack.channels[t];
                for (s, part) in [one, two].into_iter().enumerate() {
                    self.device(
                        part,
                        Group::Insert(t, s),
                        channel.slots[s],
                        ["FX 1", "FX 2"][s],
                        [EQ, DYNAMICS][s],
                    );
                }
                self.device(clock, Group::Clock(t), channel.clock, "CLOCK", LEVEL);
                for (i, part) in [flanger, filter, slicer].into_iter().enumerate() {
                    self.device(
                        part,
                        Group::Beat(t, i),
                        channel.beat[i],
                        ["FLANGER", "FILTER", "SLICER"][i],
                        EQ,
                    );
                }
            }
            Area::Gates(t) => {
                for (part, beat) in
                    columns(b, [1, 1, 1])
                        .into_iter()
                        .zip([Beat::Echo, Beat::Filter, Beat::Slicer])
                {
                    self.section(part, "", EQ);
                    let row =
                        Bounds::new(part.x + 3., part.y + 4., part.width - 6., part.height - 7.);
                    self.gate_row(row, &rack.channels[t], t, beat);
                }
            }
        }
    }

    fn gate_row(&mut self, row: Bounds, channel: &model::Channel, t: usize, beat: Beat) {
        let pattern_accent = if beat == Beat::Echo { DELAY } else { EQ };
        let label = Bounds::new(row.x, row.y, 103., row.height);
        match beat {
            Beat::Echo => self.button(
                label,
                Action::Input(t),
                if channel.echo_open {
                    "ECHO OPEN"
                } else {
                    "ECHO CLOSED"
                },
                channel.echo_open,
                DELAY,
            ),
            Beat::Filter => {
                let name = channel
                    .preset
                    .map_or("Filter rhythm", |n| FILTER_PATTERNS[n].name);
                let modified = channel
                    .preset
                    .is_some_and(|n| channel.filter != FILTER_PATTERNS[n].accents);
                self.button(
                    label,
                    Action::FilterPreset(t),
                    format!("{name}{} ›", if modified { " *" } else { "" }),
                    false,
                    EQ,
                );
            }
            Beat::Slicer => self.items.push(Widget::Caption(label, "SLICE GATE")),
        }
        let w = (row.width - 108.) / 16.;
        for step in 0..16u8 {
            let active = match beat {
                Beat::Echo => channel.echo.active(step),
                Beat::Slicer => channel.slice.active(step),
                _ => channel.filter[usize::from(step)] != 0,
            };
            self.button(
                Bounds::new(
                    row.x + 108. + f32::from(step) * w,
                    row.y,
                    w - if step % 4 == 3 { 4. } else { 2. },
                    row.height,
                ),
                Action::Step(t, beat, step),
                (step + 1).to_string(),
                active,
                pattern_accent,
            );
        }
    }

    pub fn controls(&self) -> impl Iterator<Item = (Action, Bounds, Option<Field>)> + '_ {
        self.items.iter().filter_map(|w| match w {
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
        for w in &mut self.items {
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
    pub(crate) fn draw_area(&self, c: &mut impl Canvas, area: Area) {
        for w in &self.widgets[area.index()].items {
            match w {
                Widget::Caption(b, label) => {
                    c.centered_text(b.x + b.width * 0.5, b.y + 6., 11., label, MUTED)
                }
                Widget::Section(b, label, accent) => {
                    if matches!(area, Area::Mixer(_)) {
                        c.rect(b.x, b.y, b.width, b.height, PLATE);
                        c.rect(b.x, b.y, b.width, 2., *accent);
                        c.rect(b.x, b.y + b.height - 1., b.width, 1., EDGE);
                        c.text(b.x + 5., b.y + 5., 10., label, TEXT);
                    } else {
                        c.rect(b.x, b.y, b.width, b.height, BACK);
                        c.rect(b.x + 2., b.y + 2., b.width - 4., b.height - 4., PLATE);
                        c.rect(b.x + 2., b.y + 2., b.width - 4., 2., *accent);
                        c.text(b.x + 8., b.y + 10., 12., label, TEXT);
                    }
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
                Widget::Dial(b, group, index, f, readout, accent) => {
                    let x = b.x + b.width * 0.5;
                    let fraction = f32::from(f.value - f.min) / f32::from(f.max - f.min);
                    if matches!(group, Group::Level(_)) {
                        draw_level(c, *b, b.y + b.height * 0.5, 11., fraction, *accent);
                        c.centered_text(b.x + b.width * 0.60, b.y - 12., 9., readout, TEXT);
                        continue;
                    }
                    if matches!(group, Group::Sends(_)) {
                        let compact = b.height < 39.;
                        let labels = if compact { 11. } else { 21. };
                        let radius = ((b.height - labels - 3.) * 0.5)
                            .min((b.width - 8.) * 0.5)
                            .clamp(5., 26.);
                        let y = b.y + (b.height - labels) * 0.5;
                        c.circle(x, y, radius, EDGE);
                        c.circle(x, y, radius - 1.5, BACK);
                        draw::knob_pointer(c, x, y, radius - 2., fraction, *accent);
                        if compact {
                            let name = if *index == 0 { "RV" } else { "DL" };
                            c.text(x - 22., y + radius, 9., name, MUTED);
                            c.centered_text(x + 8., y + radius, 9., readout, TEXT);
                        } else {
                            c.centered_text(x, y + radius + 1., 9., f.name, MUTED);
                            c.centered_text(x, y + radius + 11., 10., readout, TEXT);
                        }
                        continue;
                    }
                    match f.unit {
                        Unit::Volume => draw_level(c, *b, b.y + 19.5, 17., fraction, *accent),
                        Unit::Choices(_) | Unit::Beats => {
                            c.rect(b.x + 2., b.y + 6., b.width - 4., 26., BACK);
                            c.text(b.x + 5., b.y + 11., 12., "‹", MUTED);
                            c.text(b.x + b.width - 10., b.y + 11., 12., "›", MUTED);
                            c.centered_text(x, b.y + 11., 12., readout, *accent);
                        }
                        _ => {
                            c.circle(x, b.y + 19., 15., EDGE);
                            c.circle(x, b.y + 19., 13., BACK);
                            draw::dial_pointer(c, x, b.y + 19., f32::from(midi(fraction)), *accent);
                        }
                    }
                    c.centered_text(x, b.y + 31., 10., f.name, MUTED);
                    if !matches!(f.unit, Unit::Choices(_) | Unit::Beats) {
                        c.centered_text(x, b.y + 42., 11., readout, TEXT);
                    }
                }
                Widget::Reduction(b) => {
                    c.text(b.x, b.y + 1., 10., "GR", MUTED);
                    c.rect(b.x + 18., b.y + 5., b.width - 21., 5., BACK);
                }
            }
        }
    }

    pub(in crate::panel) fn draw_reduction(
        &self,
        c: &mut impl Canvas,
        editor: &Editor,
        measurements: &Measurements,
    ) {
        for (b, group) in self.widgets.iter().flat_map(|w| &w.meters) {
            let Some(node) = group.node(editor, &self.rack) else {
                continue;
            };
            let tap = match *group {
                Group::Master(_) => DynamicsTap::Master(node),
                Group::Insert(_, slot) => DynamicsTap::Insert {
                    node,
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
