use super::*;
use wavegraph::telemetry::{PeakLevel, SignalTap};
use wavegraph_ui::{
    Led, Paint, Point,
    palette::{
        Faceplate, TB303 as BASS, TR808, TR808_KEYS, TR909, drums,
        rack::{self, INK, LIVE},
    },
};

mod banks;
mod bass;
mod monitor;

const BG: u32 = 0x1A1C1C;
const ROW: u32 = 0x292D2C;
const GRID: u32 = rack::SELECTED_PLATE;
const ALT: u32 = 0x303533;
const RULE: u32 = 0x49504C;
const MUTED: u32 = 0xABB4AE;
const TEXT: u32 = 0xEFF2ED;

const FACES: [Faceplate; 4] = [BASS, BASS, TR808, TR909];

#[derive(Clone, Copy)]
enum Lamp {
    Off,
    On,
    Accent,
    Strike,
}

fn drum_lamp(c: &mut impl Canvas, t: usize, b: Bounds, state: Lamp) {
    // Keep the same 20 × 7 lens as the FM-1. The 808 has a flat cap
    // which travels on a strike. The 909 has a reflected strip.
    let (lens, core) = match (t, state) {
        (2, Lamp::Off) => (drums::OFF_808, None),
        (2, Lamp::On) => (drums::ON_808, None),
        (2, Lamp::Accent) => (drums::ACCENT_808, None),
        (2, Lamp::Strike) => (drums::STRIKE_808, None),
        (_, Lamp::Off) => (drums::OFF_909.0, Some(drums::OFF_909.1)),
        (_, Lamp::On | Lamp::Accent) => (drums::ON_909.0, Some(drums::ON_909.1)),
        (_, Lamp::Strike) => (drums::STRIKE_909.0, Some(drums::STRIKE_909.1)),
    };
    let x = (b.x + (b.width - 3. - 20.) * 0.5).round() as i32;
    let center = b.y + (b.height - 10.) * 0.5;
    let mut y = center.round() as i32;
    if t == 2 && matches!(state, Lamp::Strike) {
        // The pressed cap exposes two pixels of its dark recess.
        c.rect(x as f32, y as f32, 20., 2., drums::RIM);
        y += 2;
    }
    let led = Led {
        origin: Point::new(x, y),
        width: 20,
        rim: drums::RIM,
        lens,
        core,
    };
    let Ok(()) = led.paint(&mut c.painter());
}

fn fill(c: &mut impl Canvas, b: Bounds, color: u32) {
    c.rect(b.x, b.y, b.width, b.height, color);
}

fn button(c: &mut impl Canvas, b: Bounds, label: &str, active: bool, color: u32) {
    fill(c, b, if active { color } else { GRID });
    c.text(
        b.x + 8.,
        b.y + (b.height - 13.) * 0.5,
        12.,
        label,
        if active { INK } else { TEXT },
    );
}

fn pitch_name(number: u8) -> String {
    let names = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ];
    format!(
        "{}{}",
        names[usize::from(number % 12)],
        i16::from(number / 12) - 1
    )
}

pub(super) fn dial_pointer(c: &mut impl Canvas, x: f32, y: f32, value: u8, color: u32) {
    use core::f32::consts::PI;
    let angle = PI * (0.75 + 1.5 * f32::from(value) / 127.);
    let (sine, cosine) = angle.sin_cos();
    c.line(
        x + 3. * cosine,
        y + 3. * sine,
        x + 12. * cosine,
        y + 12. * sine,
        2.4,
        color,
    );
}

fn meter_value(peak: f32) -> f32 {
    // A 48 dB window keeps quieter instrument tails visible.
    (1. + peak.max(0.00001).log10() * 20. / 48.).clamp(0., 1.)
}

/// The static paint pass leaves a visible scale even when the transport is stopped.
fn vertical_meter(c: &mut impl Canvas, b: Bounds, peak: Option<f32>, color: u32) {
    const SEGMENTS: u8 = 20;
    let pitch = b.height / f32::from(SEGMENTS);
    let gap = (pitch * 0.15).min(2.);
    let lit = peak.map_or(f32::from(SEGMENTS), |p| {
        f32::from(SEGMENTS) * meter_value(p)
    });
    for i in 0..SEGMENTS {
        if f32::from(i) + 0.5 > lit {
            break;
        }
        let ink = match (peak, i) {
            (None, 19) => 0x513D38,
            (None, 15..19) => 0x4A4637,
            (None, _) => 0x38423D,
            (Some(_), 19) => rack::PEAK,
            (Some(_), 15..19) => rack::HOT,
            (Some(_), _) => color,
        };
        c.rect(
            b.x,
            b.y + b.height - f32::from(i + 1) * pitch,
            b.width,
            pitch - gap,
            ink,
        );
    }
}

fn meter_scale(c: &mut impl Canvas, b: Bounds, x: f32) {
    for (index, db) in ["0", "-12", "-24", "-36", "-48"].into_iter().enumerate() {
        c.text(
            x,
            b.y + (b.height - 11.) * index as f32 * 0.25,
            9.,
            db,
            MUTED,
        );
    }
}

fn fold_indicator(c: &mut impl Canvas, b: Bounds, collapsed: bool, ink: u32) {
    let x = b.x + 5.;
    let y = b.y + b.height * 0.5;
    if collapsed {
        c.triangle((x, y - 5.), (x + 7., y), (x, y + 5.), ink);
    } else {
        c.triangle((x - 1., y - 3.), (x + 9., y - 3.), (x + 4., y + 4.), ink);
    }
}

fn transport_key(c: &mut impl Canvas, b: Bounds, lit: bool) {
    let (rim, lip, face, glint, ink) = if lit {
        (
            0x43875C,
            0x349F5A,
            [0xADFFC2, 0x76EF98, 0x50CE76],
            0xCCFFD8,
            0x103A25,
        )
    } else {
        (
            0x404C45,
            0x1B3B2A,
            [0x3C674B, 0x2C513C, 0x223E2E],
            0x52795B,
            0xCAE0CE,
        )
    };
    c.rounded_rect(b, 8., rim);
    let inset = |inset, top, bottom| {
        Bounds::new(
            b.x + inset,
            b.y + top,
            b.width - 2. * inset,
            b.height - top - bottom,
        )
    };
    c.rounded_rect(inset(1.5, 1.5, 1.5), 7., 0x121A16);
    c.rounded_rect(inset(4., 4., 4.), 5., lip);
    c.rounded_gradient(inset(5., 5., 8.), 4., face);
    c.line(
        b.x + 10.,
        b.y + 6.,
        b.x + b.width - 10.,
        b.y + 6.,
        1.2,
        glint,
    );
    let x = b.x + b.width * 0.5 - 23.;
    let y = b.y + b.height * 0.5 - 1.5;
    c.triangle((x, y - 11.), (x + 18., y), (x, y + 11.), ink);
    for offset in [28., 38.] {
        c.rounded_rect(Bounds::new(x + offset, y - 10., 6., 20.), 1., ink);
    }
}

impl Panel {
    pub(crate) fn track_meter(&self, track: usize) -> SignalTap {
        let binding = &self.tracks[track].binding;
        SignalTap::Inlet {
            node: binding.mixer,
            port: binding.input,
        }
    }

    pub(crate) fn draw_chrome(&self, c: &mut impl Canvas, editor: &Editor) {
        let layout = self.layout;
        let header = layout.header;
        let left = header.bounds.x;
        c.rect(0., 0., header.bounds.width, layout.height, BG);
        fill(c, header.bounds, ROW);
        let header_bottom = header.bounds.height;
        c.rect(left, header_bottom - 1., header.bounds.width, 1., RULE);
        let scope_lane = layout.master_scope_lane();
        if scope_lane.height > 0. {
            fill(c, scope_lane, BG);
        }
        c.rack_title(left + 22., 9.);
        c.text(left + 224., 15., 10., "TEMPO", MUTED);
        button(c, SLOWER, "-", false, TEXT);
        button(c, FASTER, "+", false, TEXT);
        transport_key(c, PLAY, self.is_playing());
        c.text(left + 535., 15., 10., "POSITION", MUTED);
        button(
            c,
            layout.master_fx(),
            "MASTER FX",
            self.devices.master_open(),
            rack::LEVEL,
        );
        button(
            c,
            layout.pattern_keys_button(),
            if self.pattern_keys {
                "PATTERN KEYS ON"
            } else {
                "PATTERN KEYS OFF"
            },
            self.pattern_keys,
            rack::LEVEL,
        );
        let side = layout.master_side();
        if side.width > 0. {
            fill(c, side, ROW);
        }
        self.draw_channel_monitors(c, None);
        self.draw_lower_meters(c, None);
        if let Some([first, right]) = layout.side_meters() {
            if side.width >= 66. {
                c.text(side.x + 5., side.y + 3., 10., "MASTER OUT", TEXT);
            }
            for (meter, label) in [(first, "L"), (right, "R")] {
                if layout.meters_in_side() {
                    c.centered_text(
                        meter.x + 0.5 * meter.width,
                        meter.y - 14.,
                        10.,
                        label,
                        MUTED,
                    );
                }
                vertical_meter(c, meter, None, LIVE);
            }
            if side.width >= 90. {
                meter_scale(c, right, right.x + right.width + 4.);
            }
        }
        if !layout.meters_in_side() {
            for (channel, label) in ["L", "R"].into_iter().enumerate() {
                let meter = layout.master_meter(channel);
                c.text(meter.x - 16., meter.y - 2., 10., label, MUTED);
                fill(c, meter, INK);
            }
        }

        let bank_x = layout
            .face_fit(0)
            .to_surface(f64::from(self.artwork.bank.start + 6.), 0.)
            .0 as f32;
        // Keep the column heading with the rack as the master header widens.
        c.rect(bank_x - 4., header_bottom - 1., 78., 1., ROW);
        c.text(bank_x, header_bottom - 8., 10., "PATTERN BANK", MUTED);
        self.drum_ruler(c, None);
        for t in 0..3 {
            if let Some((gap, _)) = layout.divider(t) {
                let x = gap.x + (gap.width - 36.) * 0.5;
                c.rounded_rect(
                    Bounds::new(x, gap.y + (gap.height - 2.) * 0.5, 36., 2.),
                    1.,
                    MUTED,
                );
            }
        }
        if self.devices.open() {
            self.devices.draw(c);
        } else {
            self.footer(c, editor);
            self.scene_strip(c, editor);
        }
    }

    /// Emit a faceplate in its authored coordinate system for retained drawing.
    pub(crate) fn draw_face(&self, c: &mut impl Canvas, editor: &Editor, t: usize) {
        let art = self.artwork;
        let face = FACES[t];
        let base = art.top(t);
        // Six logical units separate the faceplate from its bank panel.
        let width = art.bank.start - 6. - 20.;
        let height = art.row_height(t);
        let colors = INSTRUMENT_COLORS[t];
        c.rect(20., base, width, height, colors.face);
        c.rect(20., base, width, 1., face.edge);
        c.rect(20., base + height - 2., width, 2., face.seam);
        let folded = art.collapsed(t);
        if !self.view.is_compact() || !folded {
            fold_indicator(c, art.fold_button(t), folded, face.accent);
        }
        button(
            c,
            art.channel_fx(t),
            "FX",
            self.devices.track_open(t),
            rack::LEVEL,
        );
        self.draw_bank(c, t, editor);
        if t < 2 {
            self.bass_dials(c, t);
            self.draw_preset_button(c, t);
        } else {
            for (k, knob) in self.track_knobs(t).enumerate() {
                let (x, y) = art.knob_center(t, k);
                c.circle(x, y, 13.5, INK);
                c.circle(x, y, 11.5, RULE);
                c.circle(x, y, 9.8, ALT);
                c.text(x - 19., y + 17., 10., knob.name, face.legend);
            }
        }
        let f = art.fader(t);
        let fy = f.y + f.height * 0.5;
        c.text(
            36.,
            fy - 7.,
            10.,
            if self.devices.level(t).1 {
                "VOL"
            } else {
                "OFF"
            },
            face.legend,
        );
        c.rect(f.x, fy - 1., f.width, 2., face.seam);
        if folded {
            if t < 2 {
                c.text(35., base + 2., 16., TITLES[t], colors.ink);
            } else {
                c.text(36., base + 7., 18., TITLES[t], colors.ink);
            }
            self.draw_overview(c, t, editor);
            return;
        }
        if t < 2 {
            self.draw_bass(c, t, editor);
            return;
        }
        c.text(36., base + 7., 21., TITLES[t], colors.ink);
        c.rect(247., base + 10., 1., height - 20., face.seam);
        let meter_y = art.channel_scope(t).y - 7.;
        c.text(36., meter_y - 5., 9., "VU", face.legend);
        c.rect(f.x, meter_y, f.width, 3., INK);
        self.drums(c, t, self.pattern(editor, t));
    }

    fn overview_step(&self, track: usize, step: usize) -> Bounds {
        let time = self.artwork.time;
        let column = time.extent() / STEPS as f32;
        Bounds::new(
            time.start + column * step as f32,
            self.artwork.top(track) + 27.,
            column - 3.,
            11.,
        )
    }

    fn draw_overview(&self, c: &mut impl Canvas, track: usize, editor: &Editor) {
        let face = FACES[track];
        let first = self.view_bar(track) * STEPS;
        let steps = &self.pattern(editor, track).steps;
        for (i, notes) in steps.iter().skip(first).take(STEPS).enumerate() {
            let b = self.overview_step(track, i);
            if i % 4 == 0 {
                c.text(
                    b.x,
                    b.y - 14.,
                    10.,
                    &(first + i + 1).to_string(),
                    face.legend,
                );
            }
            fill(
                c,
                b,
                if notes.is_empty() {
                    face.seam
                } else {
                    face.accent
                },
            );
        }
    }

    fn scene_strip(&self, c: &mut impl Canvas, editor: &Editor) {
        use super::sync_controls::{LOOP, RECEIVE, RECORD, SEND, lane_key, scene_key};
        use crate::sync::Direction;
        let layout = self.layout;
        let y = layout.footer_y(740.);
        let label_y = layout.footer_y(759.);
        let hint_y = layout.footer_y(786.);
        c.rect(0., y, layout.header.bounds.width, 66., ROW);
        c.rect(0., y, layout.header.bounds.width, 1., RULE);
        c.text(23., label_y, 12., "SCENES", TEXT);
        let scene = self.current_scene(editor);
        for (i, label) in ["A", "B", "C", "D"].into_iter().enumerate() {
            button(
                c,
                layout.footer_bounds(scene_key(i)),
                label,
                self.sync.bank.song.scenes[i] == scene,
                0x77ceaa,
            );
        }
        c.text(274., label_y, 12., "LANES", TEXT);
        for (i, label) in ["303 A", "303 B", "808", "909"].into_iter().enumerate() {
            button(
                c,
                layout.footer_bounds(lane_key(i)),
                label,
                self.sync.enabled[i],
                0x92b8b1,
            );
        }
        c.text(
            23.,
            hint_y,
            11.,
            "Click to launch  /  Shift-click to store",
            MUTED,
        );
        c.text(
            layout.footer_right_x(560.),
            label_y,
            12.,
            "FM-1 BANK SYNC",
            TEXT,
        );
        button(
            c,
            layout.footer_right_bounds(SEND),
            "Send to FM-1",
            self.sync.direction == Some(Direction::Send),
            0x77ceaa,
        );
        button(
            c,
            layout.footer_right_bounds(RECEIVE),
            "Receive from FM-1",
            self.sync.direction == Some(Direction::Receive),
            0x77ceaa,
        );
        let performance = self.sync.performance;
        button(
            c,
            layout.footer_right_bounds(RECORD),
            "REC",
            performance.is_some_and(|state| state.recording),
            0xf07b72,
        );
        button(
            c,
            layout.footer_right_bounds(LOOP),
            "LOOP",
            performance.is_some_and(|state| state.locked),
            0x77ceaa,
        );
        let bars = editor
            .arrangement()
            .map_or(self.sync.bank.song.take.bars, |song| song.take.bars);
        let position = performance.map_or(0, |state| {
            if state.progress.recording || state.progress.playing_take {
                state.progress.take_bar.saturating_add(1)
            } else {
                0
            }
        });
        c.text(
            layout.footer_right_x(1160.),
            label_y,
            12.,
            &format!("{position:02} / {bars:02}"),
            TEXT,
        );
        let status = if !self.sync.status.is_empty() {
            &self.sync.status
        } else if performance.is_some_and(|state| state.recording) {
            "Recording scene launches. Click REC to finish; the take holds 32 bars."
        } else if performance.is_some_and(|state| state.locked) {
            "Looping the take. Turn LOOP off to record a new performance."
        } else {
            "REC records scene launches. LOOP replays the take."
        };
        c.text(layout.footer_right_x(560.), hint_y, 11., status, TEXT);
    }

    fn drum_ruler(&self, c: &mut impl Canvas, playhead: Option<usize>) {
        let Some(top) = self.layout.drum_ruler_y() else {
            return;
        };
        // The two grids share a ruler until a manual allocation gives them
        // different horizontal scales. Keep each count over its own steps.
        let split = !self.layout.collapsed(2)
            && !self.layout.collapsed(3)
            && (self.layout.face_fit(2).scale() - self.layout.face_fit(3).scale()).abs()
                * f64::from(WIDTH)
                > 0.5;
        for t in 2..4 {
            if self.layout.collapsed(t) {
                continue;
            }
            let fit = self.layout.face_fit(t);
            let y = if split && t == 3 { top + 13. } else { top };
            let x = fit.to_surface(f64::from(GRID_X), 0.).0 as f32;
            let column = self.artwork.column() * fit.scale() as f32;
            if let Some(step) = playhead {
                let underline = if split { 11. } else { 17. };
                c.rect(
                    x + step as f32 * column,
                    y + underline,
                    column - 3.,
                    2.,
                    LIVE,
                );
            } else {
                let label = if split { TITLES[t] } else { "RHYTHM" };
                let rail = self.artwork.drum_gain(t, 0);
                let level_x = fit.to_surface(f64::from(rail.x), 0.).0 as f32;
                c.text(level_x, y, 10., "LEVEL", MUTED);
                c.text(
                    36.,
                    y,
                    11.,
                    label,
                    if split { FACES[t].accent } else { MUTED },
                );
                for step in 0..STEPS {
                    let quarter = step % 4 == 0;
                    if split && !quarter {
                        continue;
                    }
                    let x = x + step as f32 * column;
                    c.text(
                        x + 6.,
                        y,
                        if quarter && !split { 14. } else { 11. },
                        &(step + 1).to_string(),
                        if quarter { TEXT } else { MUTED },
                    );
                    if quarter && !split {
                        c.rect(x, y + 18., column * 4. - 3., 2., RULE);
                    }
                }
            }
            if !split {
                break;
            }
        }
    }

    fn drums(&self, c: &mut impl Canvas, t: usize, p: &Pattern) {
        let face = FACES[t];
        let first_step = self.view_bar(t) * STEPS;
        for (lane, &(pitch, label)) in lanes(t).iter().enumerate() {
            let bounds = self.artwork.cell(t, lane, 0);
            let rail = self.artwork.drum_gain(t, lane);
            let cy = rail.y + rail.height * 0.5;
            c.rect(rail.x, cy - 1., rail.width, 2., face.seam);
            let unity = rail.x + rail.width * (64. / 127.);
            c.rect(unity, cy - 5., 1., 10., face.legend);
            c.text(
                254.,
                bounds.y + (bounds.height - 12.) * 0.5,
                10.,
                label,
                face.legend,
            );
            for (s, notes) in p.steps.iter().skip(first_step).take(STEPS).enumerate() {
                let b = self.artwork.cell(t, lane, s);
                let hit = notes.iter().find(|n| lane_pitch(t, n.number) == pitch);
                c.rect(
                    b.x,
                    b.y,
                    b.width - 3.,
                    b.height - 3.,
                    if t == 2 {
                        TR808_KEYS[s / 4]
                    } else {
                        face.keys[s / 4 % 2]
                    },
                );
                c.rect(b.x, b.y + b.height - 4., b.width - 3., 1., face.seam);
                let state = match hit {
                    None => Lamp::Off,
                    Some(note) if note.velocity >= 100 => Lamp::Accent,
                    Some(_) => Lamp::On,
                };
                drum_lamp(c, t, b, state);
                if self.selected.track == t
                    && self.selected.lane == lane
                    && self.selected.step == first_step + s
                {
                    c.rect(b.x, b.y + b.height - 5., b.width - 3., 2., INK);
                }
            }
        }
    }

    fn footer(&self, c: &mut impl Canvas, editor: &Editor) {
        let at = self.selected;
        let n = self.note(editor, at);
        let color = FACES[at.track].accent;
        let layout = self.layout;
        c.rect(0., layout.footer_top, layout.header.bounds.width, 45., ROW);
        c.text(23., layout.footer_y(708.), 15., TITLES[at.track], color);
        c.text(
            133.,
            layout.footer_y(710.),
            12.,
            &format!("Step {:02}", at.step + 1),
            TEXT,
        );
        let name = if at.track < 2 {
            n.map_or_else(|| "Rest".into(), |v| pitch_name(v.number))
        } else {
            lanes(at.track)[at.lane].1.into()
        };
        c.text(243., layout.footer_y(707.), 16., &name, TEXT);
        if at.track < 2 {
            button(c, layout.footer_bounds(MINUS), "-", false, color);
            button(c, layout.footer_bounds(PLUS), "+", false, color);
            button(
                c,
                layout.footer_bounds(SLIDE),
                "Slide",
                self.pattern(editor, at.track).slide[at.step],
                color,
            );
        }
        button(c, layout.footer_bounds(HIT), "Hit", n.is_some(), color);
        if at.track != 3 {
            button(
                c,
                layout.footer_bounds(ACCENT),
                "Accent",
                n.is_some_and(|v| v.velocity >= 100),
                color,
            );
        }
        let hint = if at.track < 2 {
            "Select a step, then press a pitch key  /  Del clears"
        } else if at.track == 2 {
            "Drag to paint hits  /  Shift-click accents"
        } else {
            "Drag to paint hits  /  Enter toggles the selected step"
        };
        c.text(
            layout.footer_right_x(708.),
            layout.footer_y(709.),
            12.,
            hint,
            MUTED,
        );
    }

    pub(crate) fn draw_value(&self, c: &mut impl Canvas, control: Control, values: &ControlValues) {
        match control {
            Control::Tempo => c.text(
                self.layout.header.bounds.x + 224.,
                31.,
                19.,
                &format!("{} BPM", values.tempo),
                TEXT,
            ),
            Control::Position => {
                let step = values.step;
                let col = step % STEPS as u64;
                c.text(
                    self.layout.header.bounds.x + 535.,
                    31.,
                    19.,
                    &format!("{} . {} . {}", step / 16 + 1, col / 4 + 1, col % 4 + 1),
                    if values.playing { TEXT } else { MUTED },
                );
            }
            Control::Dial(t, i) => {
                if t < 2 {
                    let dial = self.artwork.bass_dial(t, i);
                    let Ok(()) = dial.paint_pointer(&mut c.painter(), values.position(t, i));
                } else {
                    let (x, y) = self.artwork.knob_center(t, i);
                    dial_pointer(c, x, y, values.dial(t, i), FACES[t].accent);
                }
            }
            Control::Level(t) => {
                let f = self.artwork.fader(t);
                let fy = f.y + f.height * 0.5;
                let pos = f.x + f32::from(self.devices.level(t).0) * f.width / 255.;
                c.rect(f.x, fy - 1., pos - f.x, 2., FACES[t].accent);
                c.rect(pos - 2., fy - 5., 4., 10., FACES[t].ink);
            }
            Control::DrumGain(t, lane) => {
                let rail = self.artwork.drum_gain(t, lane);
                let cy = rail.y + rail.height * 0.5;
                let length = rail.width * f32::from(self.drum_gains[t - 2][lane]) / 127.;
                c.rect(rail.x, cy - 1., length, 2., FACES[t].accent);
                c.rect(rail.x + length - 2., cy - 5., 4., 10., FACES[t].ink);
            }
            Control::Devices => self.devices.draw_values(c),
        }
    }
    pub(crate) fn draw_playback(
        &self,
        c: &mut impl Canvas,
        editor: &Editor,
        playback: &wavegraph::Playback,
    ) {
        if let Some(step) = playback.step {
            let col = (step % STEPS as u64) as usize;
            self.drum_ruler(c, Some(col));
            for (t, face) in FACES.iter().enumerate() {
                let pattern = self.pattern(editor, t);
                let Some(playing) = playback.slot(pattern.node) else {
                    continue;
                };
                let local_step = usize::from(playing.step);
                if playing.slot != self.visible_slot(t) || local_step / STEPS != self.view_bar(t) {
                    continue;
                }
                let col = local_step % STEPS;
                let notes = &pattern.steps[local_step];
                c.set_face(Some(self.layout.face_fit(t)));
                if self.artwork.collapsed(t) {
                    let b = self.overview_step(t, col);
                    c.rect(b.x, b.y + b.height + 2., b.width, 3., face.ink);
                } else if t < 2 {
                    self.draw_bass_playhead(c, t, col, notes.first());
                } else {
                    let x = GRID_X + col as f32 * self.artwork.column();
                    c.rect(
                        x,
                        self.artwork.top(t) + 3.,
                        self.artwork.column() - 3.,
                        3.,
                        face.accent,
                    );
                    for (lane, &(pitch, _)) in lanes(t).iter().enumerate() {
                        if notes.iter().any(|n| lane_pitch(t, n.number) == pitch) {
                            drum_lamp(c, t, self.artwork.cell(t, lane, col), Lamp::Strike);
                        }
                    }
                }
            }
            c.set_face(None);
        }
        let side_meters = self.layout.side_meters();
        let meters_in_side = self.layout.meters_in_side();
        let peaks = match playback.measurements.peak(SignalTap::Main) {
            Some(PeakLevel::Stereo(peaks)) => peaks,
            _ => [0.; 2],
        };
        for (channel, peak) in peaks.into_iter().enumerate() {
            if let Some(meters) = side_meters {
                vertical_meter(c, meters[channel], Some(peak), LIVE);
            }
            if meters_in_side {
                continue;
            }
            let meter = self.layout.master_meter(channel);
            let pitch = (meter.width + 1.) / 20.;
            let lit = 20. * meter_value(peak);
            for s in 0..20 {
                if s as f32 + 0.5 > lit {
                    break;
                }
                let color = if s < 15 {
                    LIVE
                } else if s < 19 {
                    rack::HOT
                } else {
                    rack::PEAK
                };
                c.rect(
                    meter.x + s as f32 * pitch,
                    meter.y,
                    pitch - 2.1,
                    meter.height,
                    color,
                );
            }
        }
        let peaks = core::array::from_fn(|track| {
            playback
                .measurements
                .peak(self.track_meter(track))
                .map_or(0., PeakLevel::maximum)
        });
        for (t, peak) in peaks.into_iter().enumerate() {
            if self.artwork.collapsed(t) {
                continue;
            }
            c.set_face(Some(self.layout.face_fit(t)));
            let level = meter_value(peak);
            if t < 2 {
                let count = (level * f32::from(bass::VU_LEDS)).round() as u8;
                bass::meter_leds(c, self.artwork.channel_scope(t).y - 7., count, true);
            } else {
                let f = self.artwork.fader(t);
                c.rect(
                    f.x,
                    self.artwork.channel_scope(t).y - 7.,
                    f.width * level,
                    3.,
                    FACES[t].accent,
                );
            }
        }
        c.set_face(None);
        self.draw_channel_monitors(c, Some(peaks));
        self.draw_lower_meters(c, Some(peaks));
        self.devices
            .draw_reduction(c, editor, &playback.measurements);
        if let Some(error) = &self.error {
            c.rect(
                self.layout.footer_right_x(700.),
                self.layout.footer_y(FOOT_Y),
                self.layout.width - 700.,
                28.,
                ROW,
            );
            c.text(
                self.layout.footer_right_x(708.),
                self.layout.footer_y(709.),
                11.,
                error,
                0xFFA481,
            );
        }
    }
}
