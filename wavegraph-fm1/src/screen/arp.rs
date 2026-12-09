//! Per-instrument arpeggiator panel and a one-octave monitor of outgoing notes.

use super::{BAND, InstrumentStyle, WIDTH, mixer::Band};
use crate::{arp::Controls, firmware::Labels, panel::Channel};
use core::fmt::Write;
use fm1_graphics::embedded_graphics::{
    prelude::{Point, Size},
    text::Alignment,
};
use fm1_rticx::bsp::display::{Error, SIZE};
use heapless::String;
use wavegraph_arp::{Division, Mode};
use wavegraph_ui::{embedded::rgb565, palette::rack};

#[derive(Clone, Copy, Eq, PartialEq)]
struct State {
    channel: Channel,
    controls: Controls,
    bpm: u16,
    note: Option<u8>,
}

#[derive(Default)]
pub(super) struct Panel {
    previous: Option<State>,
}

impl Panel {
    pub(super) async fn paint(
        &mut self,
        lcd: &mut super::PanelDisplay<'_>,
        pixels: &mut [[u8; 2]; BAND * WIDTH],
        labels: &Labels,
        note: Option<u8>,
        (colors, entering): (&InstrumentStyle, bool),
    ) -> Result<(), Error> {
        let state = State {
            channel: labels.channel,
            controls: labels.arp,
            bpm: labels.seq.transport.bpm,
            note,
        };
        let previous = self.previous.filter(|_| !entering);
        if previous == Some(state) {
            return Ok(());
        }
        let c = state.controls.config;
        let mode = match c.mode {
            Mode::Up => "Up",
            Mode::Down => "Down",
            Mode::UpDown => "Up / down",
            Mode::AsPlayed => "As played",
            Mode::Random => "Random",
        };
        let (rate, rate_step) = match c.division {
            Division::Quarter => ("1/4", 0),
            Division::Eighth => ("1/8", 1),
            Division::EighthTriplet => ("1/8 T", 2),
            Division::Sixteenth => ("1/16", 3),
            Division::SixteenthTriplet => ("1/16 T", 4),
            Division::ThirtySecond => ("1/32", 5),
        };
        let mut gate = String::<5>::new();
        write!(gate.as_mut_view(), "{}%", c.gate).expect("gate percent");
        let mut tempo = String::<8>::new();
        write!(tempo.as_mut_view(), "{} BPM", state.bpm).expect("three-digit tempo");
        for y in (0..SIZE).step_by(BAND) {
            let dirty = previous.is_none_or(|old| match y {
                0..32 => state.channel != old.channel && (8..24).contains(&y),
                32..48 => state.bpm != old.bpm,
                48..136 => c != old.controls.config,
                136..200 => note != old.note,
                _ => state.controls != old.controls,
            });
            if !dirty {
                continue;
            }
            let (x, width) = if previous.is_some() && y < 32 {
                (196, 25)
            } else {
                (0, SIZE)
            };
            let mut band = Band::new(pixels, x, y, width, BAND as u16, colors.face)
                .with_panel_type(super::lettering::panel_type(labels.focus));
            match y {
                0..48 => {
                    band.title("ARPEGGIATOR", Point::new(10, 7), colors.ink);
                    band.label(
                        labels.channel.label(),
                        Point::new(220, 9),
                        Alignment::Right,
                        colors.ink,
                    );
                    band.label(
                        labels.focus.name(),
                        Point::new(10, 31),
                        Alignment::Left,
                        colors.accent,
                    );
                    band.label(&tempo, Point::new(229, 32), Alignment::Right, colors.ink);
                    band.rect(Point::new(10, 45), Size::new(220, 1), colors.accent);
                }
                48..136 => {
                    for (x, top, label, value, setting, max) in [
                        (10, 53, "1  ORDER", mode, c.mode as u8, 4),
                        (128, 53, "2  RATE", rate, rate_step, 5),
                        (
                            10,
                            96,
                            "3  OCTAVES",
                            ["1", "2", "3", "4"][usize::from(c.octaves - 1)],
                            c.octaves - 1,
                            3,
                        ),
                        (128, 96, "4  GATE", gate.as_str(), c.gate - 1, 99),
                    ] {
                        band.label(label, Point::new(x, top), Alignment::Left, colors.accent);
                        band.knob(
                            Point::new(x + 12, top + 23),
                            setting,
                            max,
                            [colors.surface, colors.muted, colors.accent],
                        );
                        band.label(
                            value,
                            Point::new(x + 31, top + 18),
                            Alignment::Left,
                            colors.ink,
                        );
                    }
                }
                136..200 => {
                    band.label("MIDI OUT", Point::new(10, 136), Alignment::Left, colors.ink);
                    keyboard(&mut band, note, colors);
                }
                _ => {
                    band.rect(Point::new(10, 201), Size::new(220, 1), colors.accent);
                    let on = state.controls.enabled;
                    band.label(
                        "SEL / ARP",
                        Point::new(10, 206),
                        Alignment::Left,
                        colors.ink,
                    );
                    band.slide_switch(Point::new(90, 225), u8::from(on), 1, colors);
                    band.title(
                        if on { "ON" } else { "OFF" },
                        Point::new(10, 219),
                        if on { colors.selected.fill } else { colors.ink },
                    );
                    band.label(
                        "SELECT / LATCH",
                        Point::new(128, 206),
                        Alignment::Left,
                        colors.ink,
                    );
                    band.slide_switch(Point::new(210, 225), u8::from(c.latch), 1, colors);
                    band.title(
                        if c.latch { "HOLD" } else { "OFF" },
                        Point::new(128, 219),
                        if c.latch {
                            colors.selected.fill
                        } else {
                            colors.ink
                        },
                    );
                }
            }
            lcd.write_rect(x, y, width, BAND as u16, band.pixels)
                .await?;
        }
        self.previous = Some(state);
        Ok(())
    }
}

fn keyboard(band: &mut Band<'_>, note: Option<u8>, colors: &InstrumentStyle) {
    let pitch = note.map(|n| n % 12);
    let mut keycap = |key, x, width, height, idle| {
        let down = pitch == Some(key);
        let fill = if down { colors.selected.fill } else { idle };
        band.rect(Point::new(x, 151), Size::new(width, height), fill);
        // The inset stripe stays visible on a white or black key under every palette.
        if down {
            band.rect(
                Point::new(x + 4, 151 + height as i32 - 7),
                Size::new(width - 8, 3),
                colors.selected.ink,
            );
        }
    };
    for (i, key) in (0..7).zip([0, 2, 4, 5, 7, 9, 11]) {
        keycap(key, 11 + 31 * i, 30, 41, rgb565(rack::TEXT));
    }
    for (i, key) in [(1, 1), (2, 3), (4, 6), (5, 8), (6, 10)] {
        keycap(key, 2 + 31 * i, 18, 25, rgb565(rack::INK));
    }
    if let Some(n) = note {
        let mut label = String::<6>::new();
        let name = [
            "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
        ][usize::from(n % 12)];
        write!(label.as_mut_view(), "{}{}", name, i16::from(n / 12) - 1).expect("MIDI note label");
        band.label(
            &label,
            Point::new(229, 136),
            Alignment::Right,
            colors.selected.fill,
        );
    }
}
