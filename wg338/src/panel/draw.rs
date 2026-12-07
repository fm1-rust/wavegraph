use super::*;
use wavegraph_ui::{Led, Paint, Painter, Point, Rect};

mod banks;
mod bass;

const BG: u32 = 0x1A1C1C;
const ROW: u32 = 0x292D2C;
const GRID: u32 = 0x383D3A;
const ALT: u32 = 0x303533;
const RULE: u32 = 0x49504C;
const MUTED: u32 = 0xABB4AE;
const INK: u32 = 0x171B19;
const TEXT: u32 = 0xEFF2ED;
const LIVE: u32 = 0xBADE77;
const DRUM_RULER_Y: f32 = TOP[2] - 27.;

// The control strip stays dark. Each instrument has its own printed faceplate.
#[derive(Clone, Copy)]
struct Face {
    body: u32,
    ink: u32,
    legend: u32,
    edge: u32,
    seam: u32,
    keys: [u32; 2],
    accent: u32,
}

const BASS: Face = Face {
    body: 0xCBCCCE,
    ink: 0x18191B,
    legend: 0x333438,
    edge: 0xEFF0F1,
    seam: 0x85868A,
    keys: [0xDADBDD, 0xB8BABD],
    accent: 0xE2362E,
};

const EIGHT: Face = Face {
    body: 0x202122,
    ink: 0xF4F0E5,
    legend: 0xD3D0C6,
    edge: 0x48494A,
    seam: 0x555653,
    keys: [0x363638, 0x2D2D2F],
    accent: 0xF2AA48,
};

const NINE: Face = Face {
    body: 0xE5E2D7,
    ink: 0x303132,
    legend: 0x494A48,
    edge: 0xFAF7EC,
    seam: 0x918F86,
    keys: [0xC7C5BD, 0xD3D0C7],
    accent: 0xE36D28,
};
const FACES: [Face; 4] = [BASS, BASS, EIGHT, NINE];
const SWITCH_808: [u32; 4] = [0xC8513D, 0xD78642, 0xD3AC53, 0xD8D0B4];

#[derive(Clone, Copy)]
enum Lamp {
    Off,
    On,
    Strike,
}

fn drum_lamp(c: &mut impl Canvas, t: usize, b: Bounds, state: Lamp) {
    // Keep the same 20 × 7 lens as the FM-1. The 808 has a flat cap
    // which travels on a strike. The 909 has a reflected strip.
    let (lens, core) = match (t, state) {
        (2, Lamp::Off) => (0x39221C, None),
        (2, Lamp::On) => (0xD77930, None),
        (2, Lamp::Strike) => (0xFFF1AB, None),
        (_, Lamp::Off) => (0x5D483B, Some(0x786353)),
        (_, Lamp::On) => (0xDA6A28, Some(0xFFAD59)),
        (_, Lamp::Strike) => (0xFF8E37, Some(0xFFF1C9)),
    };
    let x = (b.x + (b.width - 3. - 20.) * 0.5).round() as i32;
    let center = b.y + (b.height - 10.) * 0.5;
    let mut y = center.round() as i32;
    if t == 2 && matches!(state, Lamp::Strike) {
        // The pressed cap exposes two pixels of its dark recess.
        solid(c, x, y, 20, 2, 0x302D2A);
        y += 2;
    }
    let led = Led {
        origin: Point::new(x, y),
        width: 20,
        rim: 0x302D2A,
        lens,
        core,
    };
    let Ok(()) = led.paint(c);
}

fn fill(c: &mut impl Canvas, b: Bounds, color: u32) {
    c.rect(b.x, b.y, b.width, b.height, color);
}

fn solid(c: &mut impl Canvas, x: i32, y: i32, width: u32, height: u32, color: u32) {
    let Ok(()) = Painter::fill_rect(
        c,
        Rect {
            origin: Point::new(x, y),
            width,
            height,
        },
        color,
    );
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

fn dial_pointer(c: &mut impl Canvas, x: f32, y: f32, value: u8, color: u32) {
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

fn transport_key(c: &mut impl Canvas, lit: bool) {
    let b = PLAY;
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
    pub(crate) fn draw(&self, c: &mut impl Canvas, editor: &Editor) {
        solid(c, 0, 0, WIDTH as u32, HEIGHT as u32, BG);
        solid(c, 0, 0, WIDTH as u32, 72, ROW);
        solid(c, 0, 71, WIDTH as u32, 1, RULE);
        c.text(22., 16., 31., "WG-338", TEXT);
        c.text(224., 15., 10., "TEMPO", MUTED);
        c.text(224., 31., 19., &format!("{} BPM", editor.tempo()), TEXT);
        button(c, SLOWER, "-", false, TEXT);
        button(c, FASTER, "+", false, TEXT);
        transport_key(c, self.is_playing());
        c.text(535., 15., 10., "POSITION", MUTED);
        c.text(929., 17., 10., "L", MUTED);
        c.text(929., 35., 10., "R", MUTED);
        for y in [19., 37.] {
            c.rect(945., y, 151., 9., INK);
        }

        c.text(36., DRUM_RULER_Y + 2., 11., "RHYTHM", MUTED);
        for s in 0..STEPS {
            let x = GRID_X + COLUMN * s as f32;
            let quarter = s % 4 == 0;
            c.text(
                x + 8.,
                DRUM_RULER_Y,
                if quarter { 14. } else { 11. },
                &(s + 1).to_string(),
                if quarter { TEXT } else { MUTED },
            );
            if quarter {
                c.rect(x, DRUM_RULER_Y + 18., COLUMN * 4. - 3., 2., RULE);
            }
        }

        for (t, track) in self.tracks.iter().enumerate() {
            let base = TOP[t];
            let face = FACES[t];
            solid(c, 20, base as i32, 1080, ROW_H[t] as u32, face.body);
            solid(c, 20, base as i32, 1080, 1, face.edge);
            c.rect(20., base + ROW_H[t] - 2., 1080., 2., face.seam);
            self.draw_bank(c, t, editor);
            if t < 2 {
                self.draw_bass(c, t, editor);
                continue;
            }
            c.text(36., base + 7., 21., TITLES[t], face.ink);
            c.rect(247., base + 10., 1., ROW_H[t] - 20., face.seam);
            for (k, knob) in track.knobs.iter().enumerate() {
                let (x, y) = knob_center(t, k);
                c.circle(x, y, 13.5, INK);
                c.circle(x, y, 11.5, RULE);
                c.circle(x, y, 9.8, ALT);
                c.text(x - 19., y + 17., 10., knob.name, face.legend);
            }
            let f = fader(t);
            let fy = f.y + f.height * 0.5;
            c.text(36., fy - 7., 10., "VOL", face.legend);
            c.rect(f.x, fy - 1., f.width, 2., face.seam);
            let meter_y = channel_scope(t).y - 7.;
            c.text(36., meter_y - 5., 9., "VU", face.legend);
            c.rect(f.x, meter_y, f.width, 3., INK);
            self.drums(c, t, self.pattern(editor, t));
        }
        self.footer(c, editor);
        use super::sync_controls::{RECEIVE, SEND, lane_key, scene_key};
        use crate::sync::Direction;
        c.rect(0., 740., WIDTH, 66., ROW);
        c.rect(0., 740., WIDTH, 1., RULE);
        c.text(23., 759., 12., "SCENES", TEXT);
        let scene = self.current_scene(editor);
        for (i, label) in ["A", "B", "C", "D"].into_iter().enumerate() {
            button(
                c,
                scene_key(i),
                label,
                self.sync.bank.song.scenes[i] == scene,
                0x77ceaa,
            );
        }
        c.text(274., 759., 12., "LANES", TEXT);
        for (i, label) in ["303 A", "303 B", "808", "909"].into_iter().enumerate() {
            button(c, lane_key(i), label, self.sync.enabled[i], 0x92b8b1);
        }
        c.text(
            23.,
            786.,
            11.,
            "Click to launch  /  Shift-click to store",
            MUTED,
        );
        c.text(560., 759., 12., "FM-1 BANK SYNC", TEXT);
        button(
            c,
            SEND,
            "Send to FM-1",
            self.sync.direction == Some(Direction::Send),
            0x77ceaa,
        );
        button(
            c,
            RECEIVE,
            "Receive from FM-1",
            self.sync.direction == Some(Direction::Receive),
            0x77ceaa,
        );
        c.text(
            1031.,
            759.,
            12.,
            &format!("TAKE   {} BARS", self.sync.bank.song.bars()),
            MUTED,
        );
        let status = if self.sync.status.is_empty() {
            "Receive the saved bank, or send this rack and its scenes."
        } else {
            &self.sync.status
        };
        c.text(560., 786., 11., status, TEXT);
    }

    fn drums(&self, c: &mut impl Canvas, t: usize, p: &Pattern) {
        let face = FACES[t];
        let first_step = self.view_bar(t) * STEPS;
        for (lane, &(pitch, label)) in lanes(t).iter().enumerate() {
            let bounds = cell(t, lane, 0);
            c.text(
                254.,
                bounds.y + (bounds.height - 12.) * 0.5,
                10.,
                label,
                face.legend,
            );
            for (s, notes) in p.steps.iter().skip(first_step).take(STEPS).enumerate() {
                let b = cell(t, lane, s);
                let hit = notes.iter().find(|n| n.number == pitch);
                c.rect(
                    b.x,
                    b.y,
                    b.width - 3.,
                    b.height - 3.,
                    if t == 2 {
                        SWITCH_808[s / 4]
                    } else {
                        face.keys[s / 4 % 2]
                    },
                );
                c.rect(b.x, b.y + b.height - 4., b.width - 3., 1., face.seam);
                let state = if hit.is_some() { Lamp::On } else { Lamp::Off };
                drum_lamp(c, t, b, state);
                if t == 2 && hit.is_some_and(|n| n.velocity >= 100) {
                    c.rect(b.x + 5., b.y + 5., 3., (b.height - 13.).max(3.), INK);
                }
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
        solid(c, 0, 695, WIDTH as u32, 45, ROW);
        c.text(23., 708., 15., TITLES[at.track], color);
        c.text(133., 710., 12., &format!("Step {:02}", at.step + 1), TEXT);
        let name = if at.track < 2 {
            n.map_or_else(|| "Rest".into(), |v| pitch_name(v.number))
        } else {
            lanes(at.track)[at.lane].1.into()
        };
        c.text(243., 707., 16., &name, TEXT);
        if at.track < 2 {
            button(c, MINUS, "-", false, color);
            button(c, PLUS, "+", false, color);
            button(
                c,
                SLIDE,
                "Slide",
                self.pattern(editor, at.track).slide[at.step],
                color,
            );
        }
        button(c, HIT, "Hit", n.is_some(), color);
        if at.track != 3 {
            button(
                c,
                ACCENT,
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
        c.text(708., 709., 12., hint, MUTED);
    }

    pub(crate) fn draw_playback(
        &self,
        c: &mut impl Canvas,
        editor: &Editor,
        playback: &wavegraph::Playback,
    ) {
        if let Some(step) = playback.step {
            let col = (step % STEPS as u64) as usize;
            let x = GRID_X + col as f32 * COLUMN;
            c.rect(x, DRUM_RULER_Y + 17., COLUMN - 3., 3., LIVE);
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
                if t < 2 {
                    self.draw_bass_playhead(c, t, col, notes.first());
                } else {
                    let x = GRID_X + col as f32 * COLUMN;
                    c.rect(x, TOP[t] + 3., COLUMN - 3., 3., face.accent);
                    for (lane, &(pitch, _)) in lanes(t).iter().enumerate() {
                        if notes.iter().any(|n| n.number == pitch) {
                            drum_lamp(c, t, cell(t, lane, col), Lamp::Strike);
                        }
                    }
                }
            }
        }
        if let Some(step) = playback.step.or(playback.paused_step) {
            let col = step % STEPS as u64;
            c.text(
                535.,
                31.,
                19.,
                &format!("{} . {} . {}", step / 16 + 1, col / 4 + 1, col % 4 + 1),
                if playback.step.is_some() { TEXT } else { MUTED },
            );
        } else {
            c.text(535., 31., 19., "1 . 1 . 1", MUTED);
        }
        for (channel, peak) in playback.peaks.into_iter().enumerate() {
            let y = 19. + channel as f32 * 18.;
            let lit = 20. * meter_value(peak);
            for s in 0..20 {
                if s as f32 + 0.5 > lit {
                    break;
                }
                let color = if s < 15 {
                    LIVE
                } else if s < 19 {
                    0xF2C56D
                } else {
                    0xEA745E
                };
                c.rect(945. + s as f32 * 7.6, y, 5.5, 9., color);
            }
        }
        for (t, peak) in playback.mixer_peaks.into_iter().enumerate() {
            let track = &self.tracks[t];
            for (index, knob) in track.knobs.iter().enumerate() {
                let (x, y) = knob_center(t, index);
                if t < 2 {
                    bass::pointer(c, x, y, knob.value, index);
                } else {
                    dial_pointer(c, x, y, knob.value, FACES[t].accent);
                }
            }
            let f = fader(t);
            let fy = f.y + f.height * 0.5;
            let pos = f.x + f32::from(track.volume) * f.width / 127.;
            c.rect(f.x, fy - 1., pos - f.x, 2., FACES[t].accent);
            c.rect(pos - 2., fy - 5., 4., 10., FACES[t].ink);
            let level = meter_value(peak);
            if t < 2 {
                let count = (level * f32::from(bass::VU_LEDS)).round() as u8;
                bass::meter_leds(c, t, count, true);
            } else {
                c.rect(
                    f.x,
                    channel_scope(t).y - 7.,
                    f.width * level,
                    3.,
                    FACES[t].accent,
                );
            }
        }
        if let Some(error) = &self.error {
            c.rect(700., FOOT_Y, WIDTH - 700., 28., ROW);
            c.text(708., 709., 11., error, 0xFFA481);
        }
    }
}
