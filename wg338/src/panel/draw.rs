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

pub(super) fn button(c: &mut impl Canvas, b: Bounds, label: &str, active: bool, color: u32) {
    fill(c, b, if active { color } else { GRID });
    c.centered_text(
        b.x + b.width * 0.5,
        b.centered_y(13.),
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

pub(super) fn dial_pointer(c: &mut impl Canvas, x: f32, y: f32, value: f32, color: u32) {
    knob_pointer(c, x, y, 12., value / 127., color);
}

pub(super) fn knob_pointer(
    c: &mut impl Canvas,
    x: f32,
    y: f32,
    radius: f32,
    fraction: f32,
    color: u32,
) {
    use core::f32::consts::PI;
    let angle = PI * (0.75 + 1.5 * fraction);
    let (sine, cosine) = angle.sin_cos();
    c.line(
        x + radius * 0.25 * cosine,
        y + radius * 0.25 * sine,
        x + radius * cosine,
        y + radius * sine,
        radius * 0.2,
        color,
    );
}

fn meter_value(peak: f32) -> f32 {
    // A 48 dB window keeps quieter instrument tails visible.
    (1. + peak.max(0.00001).log10() * 20. / 48.).clamp(0., 1.)
}

/// The static paint pass leaves a visible scale even when the transport is stopped.
fn channel_meter(c: &mut impl Canvas, b: Bounds, peak: Option<f32>, color: u32) {
    const SEGMENTS: u8 = 20;
    let pitch = b.width / f32::from(SEGMENTS);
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
        c.rect(b.x + f32::from(i) * pitch, b.y, pitch - gap, b.height, ink);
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

#[derive(Clone, Copy)]
enum TransportKey {
    PlayPause,
    Record,
}

fn transport_key(c: &mut impl Canvas, key: TransportKey, lit: bool) {
    use TransportKey::{PlayPause, Record};
    let (b, rim, lip, face, glint, ink) = match (key, lit) {
        (PlayPause, true) => (
            PLAY,
            0x43875C,
            0x349F5A,
            [0xADFFC2, 0x76EF98, 0x50CE76],
            0xCCFFD8,
            0x103A25,
        ),
        (PlayPause, false) => (
            PLAY,
            0x404C45,
            0x1B3B2A,
            [0x3C674B, 0x2C513C, 0x223E2E],
            0x52795B,
            0xCAE0CE,
        ),
        (Record, true) => (
            RECORD,
            0xBF5755,
            0xB6393B,
            [0xFFBCAC, 0xFF786D, 0xEA534F],
            0xFFDBCC,
            0x501916,
        ),
        (Record, false) => (
            RECORD,
            0x614949,
            0x542927,
            [0x754541, 0x59312F, 0x432725],
            0x976360,
            0xFFB7AE,
        ),
    };
    // One straight seam separates the two caps inside their shared bezel.
    let (left, right) = match key {
        PlayPause => (5., 0.),
        Record => (0., 5.),
    };
    let cap = |edge, top, bottom| {
        let l = if left > 0. { edge } else { 0.6 };
        let r = if right > 0. { edge } else { 0.6 };
        Bounds::new(b.x + l, b.y + top, b.width - l - r, b.height - top - bottom)
    };
    c.rounded_gradient(cap(2., 2., 2.), left, right, [rim, lip, lip]);
    c.rounded_gradient(cap(3., 3., 5.), left * 0.8, right * 0.8, face);
    c.line(b.x + 8., b.y + 4., b.x + b.width - 8., b.y + 4., 1.2, glint);
    let x = b.x + b.width * 0.5;
    let y = b.y + b.height * 0.5 - 1.5;
    match key {
        PlayPause => {
            c.triangle((x - 17., y - 8.), (x - 3., y), (x - 17., y + 8.), ink);
            for offset in [4., 13.] {
                c.rounded_rect(Bounds::new(x + offset, y - 7., 5., 14.), 1., ink);
            }
        }
        Record => {
            c.circle(x - 12., y, 5.5, ink);
            c.centered_text(x + 8., y - 6., 10., "REC", ink);
        }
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
        c.wordmark(left + 22., 9., Wordmark::Rack);
        c.text(number::TEMPO.x + 21., 7., 10., "TEMPO / BPM", MUTED);
        c.text(number::SHUFFLE.x + 21., 7., 10., "SHUFFLE %", MUTED);
        c.text(POSITION.x + 4., 7., 10., "POSITION", MUTED);
        self.draw_lower_meters(c, None);
        for (channel, label) in ["L", "R"].into_iter().enumerate() {
            let b = layout.master_meter(channel);
            c.text(b.x - 16., b.y + (b.height - 12.) * 0.5, 10., label, MUTED);
            c.monitor_glass(b, INK);
        }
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
        self.draw_performance(c, editor);
    }

    pub(crate) fn draw_performance(&self, c: &mut impl Canvas, editor: &Editor) {
        self.draw_deck(c, self.take_display(editor).0);
        self.draw_locators(c, editor);
        self.scene_strip(c, editor);
        self.draw_step_inspector(c, editor);
    }

    fn draw_deck(&self, c: &mut impl Canvas, recording: bool) {
        use song::Source;
        fill(c, DECK, ROW);
        let bezel = Bounds::new(PLAY.x, PLAY.y, DECK.width, PLAY.height);
        c.rounded_rect(bezel, 7., 0x80847e);
        c.rounded_rect(
            Bounds::new(
                bezel.x + 1.,
                bezel.y + 1.,
                bezel.width - 2.,
                bezel.height - 2.,
            ),
            6.,
            INK,
        );
        transport_key(c, TransportKey::PlayPause, self.is_playing());
        transport_key(c, TransportKey::Record, recording);

        let cy = SOURCE_SWITCH.y + SOURCE_SWITCH.height * 0.5;
        let rocker = Bounds::new(SOURCE_SWITCH.x + 2., cy - 5., SOURCE_SWITCH.width - 4., 10.);
        c.rounded_rect(rocker, 3., INK);
        let offset = if self.sync.source == Source::Song {
            rocker.width - 11.
        } else {
            1.
        };
        let thumb = Bounds::new(rocker.x + offset, rocker.y + 1., 10., 8.);
        c.rounded_gradient(thumb, 2., 2., [0xdfddd2, 0xaaa99e, 0x706e66]);
        for (source, label) in [(Source::Pattern, "PATTERN"), (Source::Song, "SONG")] {
            let key = self.layout.source_key(source);
            let lit = self.sync.source == source;
            let (lamp, x) = if source == Source::Pattern {
                (key.x + key.width - 5., key.x)
            } else {
                (key.x + 5., key.x + 13.)
            };
            c.circle(lamp, cy, 4.5, INK);
            c.circle(lamp, cy, 3.1, if lit { 0x93ef9e } else { 0x384c3e });
            c.text(
                x,
                key.centered_y(11.),
                10.,
                label,
                if lit { TEXT } else { MUTED },
            );
        }
    }

    fn draw_locators(&self, c: &mut impl Canvas, editor: &Editor) {
        use number::Target;
        fill(c, self.layout.locators(), ROW);
        let latch = self.layout.loop_latch();
        let x = latch.x + latch.width * 0.5;
        c.centered_text(x, 7., 10., "LOOP", MUTED);
        c.rounded_rect(latch, 3., INK);
        let body = Bounds::new(
            latch.x + 2.,
            latch.y + 2.,
            latch.width - 4.,
            latch.height - 5.,
        );
        c.rounded_gradient(body, 2., 2., [0x585c59, 0x434744, 0x353936]);
        c.rounded_rect(
            Bounds::new(x - 8., body.centered_y(4.), 16., 4.),
            1.,
            if self.sync.loop_enabled {
                0xff695a
            } else {
                0x673b38
            },
        );
        for (target, label, end) in [
            (Target::LoopStart, "START", false),
            (Target::LoopEnd, "END", true),
        ] {
            let b = self.layout.loop_counter(end);
            c.centered_text(b.x + b.width * 0.5, 7., 10., label, MUTED);
            let (value, edit) = self.number_state(target, editor);
            number::paint(c, b, target, value, edit, self.number_range(target, editor));
        }
    }

    pub(crate) fn draw_devices(&self, c: &mut impl Canvas, area: Area) {
        self.devices.draw_area(c, area);
        if let Area::Mixer(t) = area {
            self.draw_mixer_meter(c, t, None);
        }
    }

    /// Emit a faceplate in its authored coordinate system for retained drawing.
    pub(crate) fn draw_face(&self, c: &mut impl Canvas, editor: &Editor, t: usize) {
        let art = self.artwork;
        let face = FACES[t];
        let base = art.top(t);
        let width = art.bank.start - f32::from(layout::GAP) - 20.;
        let height = art.row_height(t);
        let colors = INSTRUMENT_COLORS[t];
        c.rect(20., base, width, height, colors.face);
        c.rect(20., base, width, 1., face.edge);
        c.rect(20., base + height - 2., width, 2., face.seam);
        let folded = art.collapsed(t);
        fold_indicator(c, art.fold_button(t), folded, face.accent);
        let fx = art.channel_fx(t);
        c.rect(
            fx.x - 1.,
            fx.y - 1.,
            fx.width + 2.,
            fx.height + 2.,
            face.seam,
        );
        button(c, fx, "FX", self.layout.fx_open(t), rack::LEVEL);
        self.draw_bank(c, t, editor);
        if t < 2 {
            c.wordmark(35., base + 3., Wordmark::BassLine);
            self.bass_dials(c, t);
            self.draw_presets(c, t);
        } else {
            for (k, knob) in self.track_knobs(t).enumerate() {
                let (x, y) = art.knob_center(t, k);
                c.circle(x, y, 13.5, INK);
                c.circle(x, y, 11.5, RULE);
                c.circle(x, y, 9.8, ALT);
                c.centered_text(x, y + 17., 10., knob.name, face.legend);
            }
        }
        let f = art.fader(t);
        if folded {
            if t >= 2 {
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
        c.rect(
            art.voice_panel_end(t),
            base + 10.,
            1.,
            height - 20.,
            face.seam,
        );
        let meter_y = art.channel_scope(t).y - 7.;
        c.text(36., meter_y - 5., 9., "VU", face.legend);
        c.rect(f.x, meter_y, f.width, 3., INK);
        self.drums(
            c,
            t,
            self.pattern(editor, t),
            usize::from(self.numeric_value(self.length_target(t), editor)),
        );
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
                if notes.is_empty()
                    || first + i
                        >= usize::from(self.numeric_value(self.length_target(track), editor))
                {
                    face.seam
                } else {
                    face.accent
                },
            );
        }
    }

    fn scene_strip(&self, c: &mut impl Canvas, editor: &Editor) {
        use super::song::PAGE;
        use super::sync_controls::{RECEIVE, SEND};
        use crate::sync::Direction;
        let layout = self.layout;
        let strip = layout.scene_row();
        let label_y = strip.centered_y(14.);
        fill(c, strip, ROW);
        c.rect(strip.x, strip.y, strip.width, 1., RULE);
        c.text(23., label_y, 12., "SCENES", TEXT);
        button(
            c,
            layout.store_key(),
            "STORE",
            self.destination == Some(super::banks::Destination::Scene),
            rack::LEVEL,
        );
        let scene = self.current_scene(editor);
        for (i, label) in ["A", "B", "C", "D"].into_iter().enumerate() {
            button(
                c,
                layout.scene_key(i),
                label,
                self.sync.bank.song.scenes[i] == scene,
                0x77ceaa,
            );
        }
        c.text(274., label_y, 12., "LANES", TEXT);
        for (i, label) in ["303 A", "303 B", "808", "909"].into_iter().enumerate() {
            button(c, layout.lane_key(i), label, self.sync.enabled[i], 0x92b8b1);
        }
        let (_, _, position, bars) = self.take_display(editor);
        if let Some(page) = self.song_page(editor) {
            if bars == 0 {
                c.text(562., label_y, 12., "EMPTY SONG", MUTED);
            } else {
                for (i, scene) in page.cells.into_iter().enumerate() {
                    let bar = page.first + i as u8 + 1;
                    let tile = layout.song_cell(i);
                    let x = tile.x;
                    let current = bar == position;
                    fill(c, tile, if current { 0x77ceaa } else { INK });
                    for (t, face) in FACES.iter().enumerate() {
                        if page.launches[i] & (1 << t) != 0 {
                            c.rect(x + 2. + 5. * t as f32, tile.y + 27., 4., 3., face.accent);
                        }
                    }
                    if self.sync.edit_bar == Some(bar - 1) {
                        c.rect(x, tile.y + tile.height - 2., tile.width, 2., 0xffab6f);
                    }
                    if bar <= bars {
                        c.centered_text(
                            x + 12.,
                            tile.y + 1.,
                            10.,
                            &format!("{bar:02}"),
                            if current { INK } else { MUTED },
                        );
                        c.centered_text(
                            x + 12.,
                            tile.y + 14.,
                            14.,
                            scene,
                            if current { INK } else { TEXT },
                        );
                    }
                }
                if bars > PAGE {
                    for (next, label) in [(false, "<"), (true, ">")] {
                        let key = layout.page_key(next);
                        let enabled = if next {
                            page.first + PAGE < bars
                        } else {
                            page.first > 0
                        };
                        fill(c, key, GRID);
                        c.centered_text(
                            key.x + key.width * 0.5,
                            key.centered_y(16.),
                            14.,
                            label,
                            if enabled { TEXT } else { RULE },
                        );
                    }
                }
            }
        }
        if self.sync.connected {
            c.text(layout.right_x(828.), label_y, 12., "FM-1 BANK SYNC", TEXT);
            for (key, label, direction) in [
                (SEND, "Send to FM-1", Direction::Send),
                (RECEIVE, "Receive from FM-1", Direction::Receive),
            ] {
                button(
                    c,
                    layout.sync_button(key),
                    label,
                    self.sync.direction == Some(direction),
                    0x77ceaa,
                );
            }
        }
    }

    fn drum_ruler(&self, c: &mut impl Canvas, playhead: Option<usize>) {
        let Some(ruler) = self.layout.drum_ruler() else {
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
            let y = ruler.start + 2. + if split && t == 3 { 13. } else { 0. };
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
                // Bottom-align the section headings above their controls. Split
                // rulers keep one heading line alongside each machine's count.
                let bottom = ruler.end - 2. - if split && t == 2 { 13. } else { 0. };
                c.text(level_x, bottom - 10., 10., "LEVELS", MUTED);
                c.text(
                    36.,
                    bottom - 11.,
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

    fn drums(&self, c: &mut impl Canvas, t: usize, p: &Pattern, length: usize) {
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
                    if first_step + s >= length {
                        face.seam
                    } else if t == 2 {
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

    fn draw_step_inspector(&self, c: &mut impl Canvas, editor: &Editor) {
        let at = self.selected;
        let n = self.note(editor, at);
        let color = FACES[at.track].accent;
        let layout = self.layout;
        let strip = layout.step_inspector();
        fill(c, strip, ROW);
        c.rect(strip.x, strip.y, strip.width, 1., RULE);
        c.rect(strip.x, strip.y + strip.height - 1., strip.width, 1., RULE);
        if self.confirm_project() {
            self.draw_confirmation(c);
            return;
        }
        self.draw_files(c, editor);
        if self.sync.connected
            && !self.sync.status.is_empty()
            && self.file_revision().1.is_none()
            && self.sync.edit_bar.is_none()
        {
            c.text(
                layout.right_x(900.),
                strip.centered_y(13.),
                11.,
                &self.sync.status,
                TEXT,
            );
        }
        c.text(23., strip.centered_y(17.), 15., TITLES[at.track], color);
        c.text(
            133.,
            strip.y + 13.,
            12.,
            &format!("Step {:02}", at.step + 1),
            TEXT,
        );
        let name = if at.track < 2 {
            n.map_or_else(|| "Rest".into(), |v| pitch_name(v.number))
        } else {
            lanes(at.track)[at.lane].1.into()
        };
        c.text(243., strip.y + 10., 16., &name, TEXT);
        if at.track < 2 {
            button(c, layout.inspector_key(MINUS), "-", false, color);
            button(c, layout.inspector_key(PLUS), "+", false, color);
            button(
                c,
                layout.inspector_key(SLIDE),
                "Slide",
                self.pattern(editor, at.track).slide[at.step],
                color,
            );
        }
        button(c, layout.inspector_key(HIT), "Hit", n.is_some(), color);
        if at.track != 3 {
            button(
                c,
                layout.inspector_key(ACCENT),
                "Accent",
                n.is_some_and(|v| v.velocity >= 100),
                color,
            );
        }
    }

    pub(crate) fn draw_value(&self, c: &mut impl Canvas, control: Control, values: &ControlValues) {
        match control {
            Control::Tempo => number::paint(
                c,
                number::TEMPO,
                number::Target::Tempo,
                values.tempo.0,
                values.tempo.1,
                number::Target::Tempo.range(),
            ),
            Control::ShuffleAmount => number::paint(
                c,
                number::SHUFFLE,
                number::Target::Shuffle,
                values.shuffle_amount.0,
                values.shuffle_amount.1,
                number::Target::Shuffle.range(),
            ),
            Control::TrackShuffle(t) => {
                if values.track_shuffle(t) {
                    fill(
                        c,
                        self.artwork.shuffle_lamp(t),
                        INSTRUMENT_COLORS[t].scope.trace,
                    );
                }
            }
            Control::Length(t) => {
                let (n, edit) = values.length(t);
                number::paint(
                    c,
                    self.artwork.bank_length(t),
                    self.length_target(t),
                    n,
                    edit,
                    self.length_target(t).range(),
                );
            }
            Control::Position => {
                if let Some(bars) = values.song_bars {
                    c.text(POSITION.x + 58., 7., 10., &format!("{bars:02} BARS"), MUTED);
                }
                let step = values.step;
                let col = step % STEPS as u64;
                c.text(
                    POSITION.x + 4.,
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
                    dial_pointer(c, x, y, values.position(t, i), FACES[t].accent);
                }
            }
            Control::DrumGain(t, lane) => {
                let rail = self.artwork.drum_gain(t, lane);
                let cy = rail.y + rail.height * 0.5;
                let length = rail.width * f32::from(self.drum_gains[t - 2][lane]) / 127.;
                c.rect(rail.x, cy - 1., length, 2., FACES[t].accent);
                c.rect(rail.x + length - 2., cy - 5., 4., 10., FACES[t].ink);
            }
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
        let peaks = match playback.measurements.peak(SignalTap::Main) {
            Some(PeakLevel::Stereo(peaks)) => peaks,
            _ => [0.; 2],
        };
        for (channel, peak) in peaks.into_iter().enumerate() {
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
        for (t, peak) in peaks.into_iter().enumerate() {
            self.draw_mixer_meter(c, t, Some(peak));
        }
        self.draw_lower_meters(c, Some(peaks));
        self.devices.draw_reduction(c, &playback.measurements);
        if let Some(error) = &self.error {
            c.rect(
                self.layout.right_x(700.),
                self.layout.inspector_key(HIT).y,
                self.layout.width - 700.,
                28.,
                ROW,
            );
            c.text(
                self.layout.right_x(708.),
                self.layout.step_inspector().y + 11.,
                11.,
                error,
                0xFFA481,
            );
        }
    }
}
