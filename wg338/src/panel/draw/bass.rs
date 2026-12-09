//! Silver bass-line panels. Keys and switches use the same bounds as the editor.

use super::*;
use wavegraph_ui::{Dial, DialColors};

const CAP: u32 = 0xD9DADC;
const MARK: u32 = 0x191A1C;

fn dial_scale(index: usize) -> u8 {
    if index < 6 { 2 } else { 1 }
}

/// The FM-1 dial supplies the cached skirt, cap, bevel and printed graduations.
/// Its witness mark is drawn with continuous rotation in the live pass below.
fn dial(c: &mut impl Canvas, x: f32, y: f32, index: usize) {
    let dial = Dial {
        center: Point::new(x as i32, y as i32),
        scale: dial_scale(index),
        pointer: Point::new(0, 0),
        colors: DialColors {
            shadow: 0x8E9093,
            skirt: 0x54565A,
            bevel: 0xF4F5F5,
            cap: CAP,
            tick: MARK,
            pointer: CAP,
        },
    };
    let Ok(()) = dial.paint(c);
}

pub(super) fn pointer(c: &mut impl Canvas, x: f32, y: f32, value: u8, index: usize) {
    let scale = f32::from(dial_scale(index));
    let angle = core::f32::consts::PI * (0.75 + 1.5 * f32::from(value) / 127.);
    let (dy, dx) = angle.sin_cos();
    c.line(
        x + 2. * scale * dx,
        y + 2. * scale * dy,
        x + 7. * scale * dx,
        y + 7. * scale * dy,
        1.8 * scale,
        MARK,
    );
}

fn round_lamp(c: &mut impl Canvas, x: f32, y: f32, state: Lamp) {
    let (lens, reflection) = match state {
        Lamp::Off => (0x672824, 0x9C534D),
        Lamp::On | Lamp::Accent => (0xD52A23, 0xFF9181),
        Lamp::Strike => (0xFF4832, 0xFFE6BA),
    };
    c.circle(x, y, 4.1, 0x414044);
    c.circle(x, y - 0.2, 3.2, lens);
    c.circle(x - 0.9, y - 1.2, 0.9, reflection);
}

fn wave_switch(c: &mut impl Canvas, b: Bounds, square: bool) {
    fill(c, b, BASS.seam);
    for side in [false, true] {
        let x = b.x + if side { b.width * 0.5 } else { 0. };
        let active = side == square;
        let ink = if active { BASS.edge } else { BASS.ink };
        c.rect(
            x + 1.,
            b.y + 1.,
            b.width * 0.5 - 2.,
            b.height - 3.,
            if active { BASS.ink } else { BASS.keys[0] },
        );
        let x = x + 5.;
        let y = b.y + 6.;
        if side {
            c.line(x, y + 8., x + 4., y + 8., 1.5, ink);
            c.line(x + 4., y + 8., x + 4., y, 1.5, ink);
            c.line(x + 4., y, x + 12., y, 1.5, ink);
            c.line(x + 12., y, x + 12., y + 8., 1.5, ink);
            c.line(x + 12., y + 8., x + 16., y + 8., 1.5, ink);
        } else {
            c.line(x, y + 8., x + 13., y, 1.5, ink);
            c.line(x + 13., y, x + 13., y + 8., 1.5, ink);
        }
    }
}

fn muffler(c: &mut impl Canvas, layout: RackLayout, t: usize, selected: u8) {
    c.text(
        35.,
        layout.muffler_switch(t, 0).y + 4.,
        10.,
        "MUFFLER",
        BASS.ink,
    );
    for (detent, label) in (0..3).zip(["OFF", "1", "2"]) {
        let b = layout.muffler_switch(t, detent);
        let active = detent == selected;
        fill(c, b, 0x545559);
        c.rect(
            b.x + 1.,
            b.y + 1.,
            b.width - 2.,
            b.height - 3.,
            if active { 0x343438 } else { BASS.keys[0] },
        );
        c.centered_text(
            b.x + b.width * 0.5,
            b.y + 2.,
            10.,
            label,
            if active { BASS.edge } else { BASS.ink },
        );
        if active {
            c.rect(b.x + 5., b.y + b.height - 5., b.width - 10., 2., 0xFF6A59);
        }
    }
}

pub(super) const VU_LEDS: u8 = 16;

pub(super) fn meter_leds(c: &mut impl Canvas, y: f32, count: u8, on: bool) {
    if !on {
        c.text(35., y - 6., 10., "VU", BASS.ink);
        c.rounded_rect(Bounds::new(67., y - 4.5, 125., 9.), 3., 0x353033);
    }
    let (rim, lens, reflection) = if on {
        (0xAB2B2C, 0xFF4C3B, 0xFFB9A2)
    } else {
        (0x321F21, 0x602F31, 0x8B4947)
    };
    for i in 0..count {
        let x = 72. + 7.65 * f32::from(i);
        c.circle(x, y, 3.1, rim);
        c.circle(x, y - 0.1, 2.35, lens);
        c.circle(x - 0.55, y - 0.9, 0.7, reflection);
    }
}

fn pitch_lamp(c: &mut impl Canvas, b: Bounds, state: Lamp) {
    round_lamp(c, b.x + b.width * 0.5, b.y + 5.5, state);
}

fn pitch_key(c: &mut impl Canvas, b: Bounds, pitch: u8, enabled: bool, selected: bool) {
    let black = is_black(pitch);
    let center = b.x + b.width * 0.5;
    // The piano diagram is the full hit target; the narrow inset is its actuator.
    fill(c, b, BASS.ink);
    let bed = if black { 0x37383C } else { 0xE3E3E3 };
    c.rect(b.x + 1., b.y + 1., b.width - 2., b.height - 2., bed);
    let width = if black { 10. } else { 14. };
    let x = center - width * 0.5;
    let y = b.y + 12.;
    let h = b.height - 16.;
    let (lip, top) = if black {
        (0xAEAFB1, 0x64666A)
    } else {
        (0xFCFCFB, 0xBCBEC1)
    };
    c.rect(x - 1., y - 1., width + 2., h + 3., 0x424346);
    c.rect(x, y, width, h, lip);
    c.rect(
        x + 1.,
        y + 1.,
        width - 2.,
        h - 2.,
        if enabled { top } else { bed },
    );
    pitch_lamp(c, b, if selected { Lamp::On } else { Lamp::Off });
    if !black {
        const NAMES: [&str; 13] = ["C", "", "D", "", "E", "F", "", "G", "", "A", "", "B", "C"];
        c.text(
            b.x + 4.,
            b.y + b.height - 13.,
            10.,
            NAMES[usize::from(pitch)],
            if enabled { BASS.ink } else { BASS.seam },
        );
    }
}

fn step_light(c: &mut impl Canvas, b: Bounds, state: Lamp) {
    round_lamp(c, b.x + b.width - 7., b.y + 8., state);
}

impl Panel {
    pub(super) fn bass_dials(&self, c: &mut impl Canvas, t: usize) {
        for (index, knob) in self.tracks[t].knobs.iter().enumerate() {
            let (x, cy) = self.artwork.knob_center(t, index);
            dial(c, x, cy, index);
            let label_y = cy + if index < 6 { 23. } else { 12. };
            let size = if index < 6 { 11. } else { 10. };
            c.centered_text(x, label_y, size, knob.name, BASS.ink);
        }
    }

    pub(super) fn draw_bass(&self, c: &mut impl Canvas, t: usize, editor: &Editor) {
        let y = self.artwork.top(t);
        let track = &self.tracks[t];
        let step = self.bass_step_index(t);
        let first_step = self.view_bar(t) * STEPS;
        let note = self.bass_note(editor, t);
        let pattern = self.pattern(editor, t);
        c.text(34., y + 3., 18., "Bass Line", BASS.ink);
        c.text(35., y + 24., 12., TITLES[t], BASS.ink);
        wave_switch(c, self.artwork.waveform(t), track.square);
        muffler(c, self.artwork, t, track.muffler);
        c.rect(
            203.,
            y + 7.,
            1.,
            self.artwork.row_height(t) - 15.,
            BASS.seam,
        );
        c.rect(
            703.,
            y + 7.,
            1.,
            self.artwork.row_height(t) - 15.,
            BASS.seam,
        );
        meter_leds(c, self.artwork.channel_scope(t).y - 7., VU_LEDS, false);

        let octave = self.bass_octave(t);
        // Paint the five shorter accidentals last, like a physical keyboard.
        for black in [false, true] {
            for pitch in (0..=12).filter(|&pitch| is_black(pitch) == black) {
                let key = octave + pitch;
                pitch_key(
                    c,
                    self.artwork.bass_key(t, pitch),
                    pitch,
                    key <= 127,
                    note.is_some_and(|n| n.number == key),
                );
            }
        }

        c.text(self.artwork.time.start, y + 4., 12., "EDIT STEP", BASS.ink);
        c.text(
            801.,
            y + 4.,
            12.,
            &format!("{:02}", first_step + step + 1),
            BASS.ink,
        );
        let note_text = note.map_or_else(|| "Rest".into(), |n| pitch_name(n.number));
        c.text(840., y + 4., 12., &note_text, BASS.ink);
        let octave_label = format!(
            "{} – {}",
            pitch_name(octave),
            pitch_name((octave + 12).min(127))
        );
        c.text(979., y + 4., 11., &octave_label, BASS.legend);
        for (s, notes) in pattern
            .steps
            .iter()
            .skip(first_step)
            .take(STEPS)
            .enumerate()
        {
            let b = self.artwork.bass_step(t, s);
            let selected = step == s;
            fill(c, b, if selected { BASS.ink } else { BASS.seam });
            c.rect(
                b.x + 1.,
                b.y + 1.,
                b.width - 2.,
                b.height - if selected { 4. } else { 2. },
                BASS.keys[s / 4 % 2],
            );
            c.text(
                b.x + 4.,
                b.y + 1.,
                9.,
                &(first_step + s + 1).to_string(),
                BASS.legend,
            );
            let name = notes
                .first()
                .map_or_else(|| "–".into(), |n| pitch_name(n.number));
            c.text(b.x + 4., b.y + 9., 11., &name, BASS.ink);
            if b.height >= 52. {
                if notes.first().is_some_and(|n| n.velocity >= 100) {
                    c.text(b.x + 4., b.y + 25., 9., "ACCENT", BASS.ink);
                }
                if pattern.slide[first_step + s] {
                    c.text(b.x + 4., b.y + 36., 9., "SLIDE", BASS.ink);
                }
            }
            step_light(
                c,
                b,
                if notes.is_empty() {
                    Lamp::Off
                } else {
                    Lamp::On
                },
            );
        }
        for (action, label, active) in [
            (BassAction::OctaveDown, "OCT −", false),
            (BassAction::OctaveUp, "OCT +", false),
            (BassAction::Rest, "REST", note.is_none()),
            (
                BassAction::Accent,
                "ACCENT",
                note.is_some_and(|n| n.velocity >= 100),
            ),
            (BassAction::Slide, "SLIDE", pattern.slide[first_step + step]),
        ] {
            let b = self.artwork.bass_action(t, action);
            fill(c, b, BASS.seam);
            c.rect(
                b.x + 1.,
                b.y + 1.,
                b.width - 2.,
                b.height - 3.,
                BASS.keys[0],
            );
            c.text(b.x + 5., b.y + 6., 10., label, BASS.ink);
            if matches!(
                action,
                BassAction::Rest | BassAction::Accent | BassAction::Slide
            ) {
                round_lamp(
                    c,
                    b.x + b.width - 9.,
                    b.y + b.height * 0.5,
                    if active { Lamp::On } else { Lamp::Off },
                );
            }
        }
    }

    pub(super) fn draw_bass_playhead(
        &self,
        c: &mut impl Canvas,
        t: usize,
        step: usize,
        note: Option<&Note>,
    ) {
        step_light(c, self.artwork.bass_step(t, step), Lamp::Strike);
        if let Some(pitch @ 0..=12) = note.and_then(|n| n.number.checked_sub(self.bass_octave(t))) {
            pitch_lamp(c, self.artwork.bass_key(t, pitch), Lamp::Strike);
        }
    }
}
