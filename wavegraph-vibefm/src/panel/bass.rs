//! Rasterize the instrument-owned wide faceplate in the VIBE framebuffer.

use super::{Frame, ink};
use core::fmt::Write as _;
use heapless::String;
use wavegraph_303::{
    Message, Parameter, Program, Tb303,
    ui::touch::{self, Cell},
};
use wavegraph_ui::{
    Colorable, Embedded, Paint,
    embedded::{
        rgb565,
        tb303::{DIAL, GRAPHITE, IVORY, LAMP, LAMP_OFF, OXIDE},
    },
    embedded_graphics::{pixelcolor::Rgb565, prelude::Point},
    lettering::{BASS_LINE, HEADING, LEGEND, TB303},
    palette::TB303 as PLATE,
};

const ENCODERS: [&str; 4] = ["1", "2", "3", "4"];

fn knob(frame: &mut Frame<'_>, cell: Cell, view: &View, message: Message, assigned: bool) {
    let colors = Tb303::COLOR_SCHEME.to_rgb565();
    let x = cell.bounds.origin.x;
    let y = cell.bounds.origin.y;
    let primary = touch::bank(cell.parameter) == 0;
    let (paper, rail, print) = if primary {
        (colors.surface, GRAPHITE, IVORY)
    } else {
        (rgb565(PLATE.keys[0]), colors.face, GRAPHITE)
    };
    frame.rect(x, y, cell.bounds.width, cell.bounds.height, paper);
    frame.rect(x, y, cell.bounds.width, 1, IVORY);
    frame.rect(x, y + 58, cell.bounds.width, 20, rail);
    frame.rect(x, y + 78, cell.bounds.width, 1, rgb565(PLATE.seam));
    let dial = cell.dial(view.program.midi_value(cell.parameter), DIAL);
    let mut painter = Embedded::new(&mut *frame);
    let Ok(()) = dial.paint(&mut painter);
    let clip = view.automation[cell.parameter as usize];
    if clip <= 127 {
        let tip = wavegraph_ui::dial_pointer(clip, 127);
        let offset = wavegraph_ui::Point::new(tip.x * 13 / 7 - 1, tip.y * 11 / 7);
        let Ok(()) = dial.paint_marker(&mut painter, offset, OXIDE);
    }
    let (number, unit) = touch::readout(message).expect("rotary control");
    let mut digits = String::<8>::new();
    write!(digits, "{number}").expect("a signed four-digit panel value fits");
    let glass = rgb565(PLATE.legend);
    frame.rect(x + 68, y + 12, 48, 36, glass);
    frame.text(
        Point::new(x + 72, y + 16),
        digits.as_str(),
        HEADING,
        1,
        ink(glass, IVORY),
    );
    frame.text(
        Point::new(x + 72, y + 31),
        unit,
        LEGEND,
        1,
        ink(glass, IVORY),
    );

    if assigned {
        frame.rect(x + 3, y + 61, 13, 13, LAMP_OFF);
        frame.text(
            Point::new(x + 6, y + 61),
            ENCODERS[usize::from(cell.encoder)],
            HEADING,
            1,
            ink(LAMP_OFF, LAMP),
        );
    }
    let legend = cell.label();
    let w = i32::try_from(HEADING.width() * legend.len()).expect("panel legend width");
    frame.text(
        Point::new(x + 60 - w / 2, y + 61),
        legend,
        HEADING,
        1,
        ink(rail, print),
    );
}

fn switch(frame: &mut Frame<'_>, cell: Cell, active: Message, assigned: bool) {
    let paper = Tb303::COLOR_SCHEME.to_rgb565().face;
    let x = cell.bounds.origin.x;
    let y = cell.bounds.origin.y;
    frame.rect(x, y, cell.bounds.width, cell.bounds.height, paper);
    frame.text(
        Point::new(x + 8, y + 3),
        cell.label(),
        LEGEND,
        1,
        ink(paper, GRAPHITE),
    );
    if assigned {
        frame.text(
            Point::new(x + 110, y + 3),
            ENCODERS[usize::from(cell.encoder)],
            LEGEND,
            1,
            ink(paper, OXIDE),
        );
    }
    for (label, position, bounds) in cell.stops() {
        let (key, print): (Rgb565, Rgb565) = if cell.parameter.message(position) == active {
            (LAMP_OFF, IVORY)
        } else {
            (rgb565(PLATE.keys[1]), GRAPHITE)
        };
        frame.rect(
            bounds.origin.x,
            bounds.origin.y,
            bounds.width,
            bounds.height,
            key,
        );
        let w = i32::try_from(HEADING.width() * label.len()).expect("switch legend width");
        frame.text(
            Point::new(bounds.center().x - w / 2, bounds.origin.y + 3),
            label,
            HEADING,
            1,
            ink(key, print),
        );
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct View {
    pub(super) program: Program,
    pub(super) automation: [u8; 10],
    pub(super) bank: u8,
}

pub(super) fn draw(frame: &mut Frame<'_>, view: &View, previous: Option<&View>) {
    if previous.is_none() {
        let paper = Tb303::COLOR_SCHEME.to_rgb565().face;
        frame.rect(0, 32, 216, 42, paper);
        let print = ink(paper, GRAPHITE);
        frame.mask(Point::new(12, 44), TB303, 1, print);
        frame.mask(Point::new(101, 45), BASS_LINE, 1, print);
    }
    for cell in touch::cells() {
        let index = cell.parameter as usize;
        let base = view.program.message(cell.parameter);
        let assigned = touch::bank(cell.parameter) == view.bank;
        let clip = view.automation[index];
        if previous.is_some_and(|old| {
            old.automation[index] == clip
                && old.program.message(cell.parameter) == base
                && (touch::bank(cell.parameter) == old.bank) == assigned
        }) {
            continue;
        }
        let message = if clip <= 127 {
            cell.parameter.message(clip)
        } else {
            base
        };
        match cell.parameter {
            Parameter::Waveform | Parameter::Muffler => switch(frame, cell, message, assigned),
            _ => knob(frame, cell, view, message, assigned),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panel::PIXELS;

    #[test]
    fn bank_and_switch_edits_restore_the_same_panel_as_a_fresh_draw() {
        let mut retained = [0; PIXELS];
        let mut fresh = [0; PIXELS];
        let mut view = View {
            program: Program::default(),
            automation: [255; 10],
            bank: 0,
        };
        draw(&mut Frame(&mut retained), &view, None);
        for (bank, parameter) in [
            (1, Parameter::Tuning),
            (2, Parameter::Muffler),
            (0, Parameter::Waveform),
        ] {
            let previous = view;
            view.automation[parameter as usize] = 127;
            view.bank = bank;
            draw(&mut Frame(&mut retained), &view, Some(&previous));
            draw(&mut Frame(&mut fresh), &view, None);
            assert_eq!(retained.as_slice(), fresh.as_slice());
        }
    }
}
