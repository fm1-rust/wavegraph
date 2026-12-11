//! A sixteenth-note pad grid. Every row is a beat, every tab is a bar.
//! Keep the edit cursor independent of the playhead on the audio thread.
#![allow(
    clippy::arithmetic_side_effects,
    reason = "A factory phrase has at most four bars, and all fixed grid coordinates fit the panel."
)]

use crate::panel::{Frame, ink, note_name, scheme};
use heapless::String;
use wavegraph_core::midi::MidiMessage;
use wavegraph_patterns::{Bank, SLOT_NAMES, SLOTS};
use wavegraph_sequencer::TICKS_PER_STEP;
use wavegraph_ui::{
    Embedded, Led, Paint,
    embedded::rgb565,
    embedded_graphics::prelude::Point,
    lettering::{GRID, HEADING, LEGEND},
    palette::rack,
};

const BAR: u8 = 16;
const TAB_X: i32 = 128;
const TAB_Y: i32 = 68;
const TAB_WIDTH: i32 = 85;
const LEFT: i32 = 37;
const TOP: i32 = 104;
const COLUMN: i32 = 109;
const ROW: i32 = 43;

#[derive(Clone, Copy, Default)]
struct Step {
    first: Option<u8>,
    drums: u8,
    velocity: u8,
}

struct Phrase {
    slot: u8,
    bars: u8,
    cursor: u8,
    steps: [Step; 64],
}

impl Phrase {
    fn load(bank: Bank, slot: u8) -> Self {
        let clip = bank.clip(usize::from(slot)).expect("factory slot");
        let mut result = Self {
            slot,
            bars: clip.bars,
            cursor: 0,
            steps: [Step::default(); 64],
        };
        for &event in clip.events {
            if let MidiMessage::On(hit) = event.message() {
                let step = &mut result.steps[usize::from(event.tick() / TICKS_PER_STEP)];
                step.first.get_or_insert(hit.number);
                step.velocity = step.velocity.max(hit.velocity);
                let voice = match bank {
                    Bank::Tr808 => {
                        wavegraph_808::Voice::from_midi_note(hit.number).map(|v| v as u8)
                    }
                    Bank::Tr909 => {
                        wavegraph_909::Voice::from_midi_note(hit.number).map(|v| v as u8)
                    }
                    _ => None,
                };
                if let Some(voice) = voice {
                    step.drums |= 1 << voice;
                }
            }
        }
        result
    }
}

pub(crate) struct PatternPage {
    phrases: [Phrase; 4],
    muted: [[u64; SLOTS]; 4],
}

impl Default for PatternPage {
    fn default() -> Self {
        Self {
            phrases: Bank::ACID_RACK.map(|bank| Phrase::load(bank, 0)),
            muted: [[0; SLOTS]; 4],
        }
    }
}

impl PatternPage {
    pub(crate) fn rings(&self, channel: usize) -> [f32; 3] {
        let phrase = &self.phrases[channel];
        let enabled = phrase.steps[usize::from(phrase.cursor)].first.is_some()
            && self.mask(channel, phrase.slot) & (1 << phrase.cursor) == 0;
        [
            f32::from(phrase.cursor) / f32::from(phrase.bars * BAR - 1),
            f32::from(phrase.cursor / BAR) / f32::from((phrase.bars - 1).max(1)),
            f32::from(u8::from(enabled)),
        ]
    }

    pub(crate) fn slot(&self, channel: usize) -> u8 {
        self.phrases[channel].slot
    }

    pub(crate) fn select(&mut self, channel: usize, slot: u8) {
        if usize::from(slot) < SLOTS && slot != self.slot(channel) {
            self.phrases[channel] = Phrase::load(Bank::ACID_RACK[channel], slot);
        }
    }

    pub(crate) fn mask(&self, channel: usize, slot: u8) -> u64 {
        self.muted[channel][usize::from(slot)]
    }

    pub(crate) fn turn_step(&mut self, channel: usize, delta: i8) {
        let phrase = &mut self.phrases[channel];
        phrase.cursor = phrase
            .cursor
            .saturating_add_signed(delta)
            .min(phrase.bars * BAR - 1);
    }

    pub(crate) fn turn_bar(&mut self, channel: usize, delta: i8) {
        let phrase = &mut self.phrases[channel];
        let bar = (phrase.cursor / BAR)
            .saturating_add_signed(delta)
            .min(phrase.bars - 1);
        phrase.cursor = bar * BAR + phrase.cursor % BAR;
    }

    pub(crate) fn enable(&mut self, channel: usize, on: bool) {
        let phrase = &self.phrases[channel];
        let mask = &mut self.muted[channel][usize::from(phrase.slot)];
        if phrase.steps[usize::from(phrase.cursor)].first.is_some() {
            let bit = 1_u64 << phrase.cursor;
            if on {
                *mask &= !bit;
            } else {
                *mask |= bit;
            }
        }
    }

    pub(crate) fn toggle(&mut self, channel: usize) {
        let phrase = &self.phrases[channel];
        self.enable(
            channel,
            self.mask(channel, phrase.slot) & (1 << phrase.cursor) != 0,
        );
    }

    pub(crate) fn touch(&mut self, channel: usize, x: i32, y: i32) -> bool {
        let phrase = &mut self.phrases[channel];
        if (TAB_Y..TAB_Y + 28).contains(&y)
            && (TAB_X..TAB_X + TAB_WIDTH * i32::from(phrase.bars)).contains(&x)
            && (x - TAB_X) % TAB_WIDTH < TAB_WIDTH - 4
        {
            let bar = u8::try_from((x - TAB_X) / TAB_WIDTH).expect("bar tab");
            phrase.cursor = bar * BAR + phrase.cursor % BAR;
            return true;
        }
        if !(LEFT..LEFT + 4 * COLUMN).contains(&x)
            || !(TOP..TOP + 4 * ROW).contains(&y)
            || (x - LEFT) % COLUMN >= COLUMN - 4
            || (y - TOP) % ROW >= ROW - 4
        {
            return false;
        }
        let index = (y - TOP) / ROW * 4 + (x - LEFT) / COLUMN;
        phrase.cursor = phrase.cursor / BAR * BAR + u8::try_from(index).expect("step pad");
        self.toggle(channel);
        true
    }

    pub(crate) fn draw(&self, frame: &mut Frame<'_>, channel: usize, playhead: Option<u8>) {
        let phrase = &self.phrases[channel];
        let color = scheme(channel);
        let back = rgb565(rack::BACK);
        let trace = rgb565(color.scope.trace);
        frame.rect(0, 32, 480, 250, back);
        frame.text(Point::new(10, 40), "PATTERN", HEADING, 1, ink(back, trace));
        frame.text(
            Point::new(68, 37),
            &number(phrase.slot + 1),
            GRID,
            1,
            ink(back, trace),
        );
        let mut name = String::<40>::new();
        for ch in SLOT_NAMES[usize::from(phrase.slot)].chars() {
            name.push(if ch.is_ascii() { ch } else { '-' })
                .expect("factory name");
        }
        frame.text(
            Point::new(128, 37),
            &name,
            GRID,
            1,
            ink(back, rgb565(rack::TEXT)),
        );
        frame.text(
            Point::new(12, 76),
            "EDIT BAR",
            HEADING,
            1,
            ink(back, rgb565(rack::MUTED)),
        );
        for bar in 0..phrase.bars {
            let x = TAB_X + i32::from(bar) * TAB_WIDTH;
            let fill = rgb565(if bar == phrase.cursor / BAR {
                rack::SELECTED_PLATE
            } else {
                rack::PLATE
            });
            frame.rect(x, TAB_Y, 81, 28, fill);
            frame.text(
                Point::new(x + 13, TAB_Y + 6),
                "BAR",
                HEADING,
                1,
                ink(fill, rgb565(rack::TEXT)),
            );
            frame.text(
                Point::new(x + 48, TAB_Y + 6),
                &number(bar + 1),
                HEADING,
                1,
                ink(fill, rgb565(rack::TEXT)),
            );
            if bar == phrase.cursor / BAR {
                frame.rect(x, TAB_Y, 3, 28, trace);
            }
        }
        let first = phrase.cursor / BAR * BAR;
        let mask = self.mask(channel, phrase.slot);
        for i in first..first + BAR {
            let (x, y) = cell(i);
            let step = phrase.steps[usize::from(i)];
            let muted = mask & (1 << i) != 0;
            let active = step.first.is_some() && !muted;
            let fill = rgb565(if active { color.surface } else { rack::PLATE });
            if i % 4 == 0 {
                frame.text(
                    Point::new(7, y + 10),
                    &number(i % BAR / 4 + 1),
                    HEADING,
                    1,
                    ink(back, rgb565(rack::MUTED)),
                );
            }
            frame.rect(x, y, 105, 39, fill);
            if i == phrase.cursor {
                frame.rect(
                    x,
                    y,
                    3,
                    39,
                    rgb565(if active {
                        color.accent
                    } else {
                        color.scope.trace
                    }),
                );
            }
            frame.text(
                Point::new(x + 7, y + 4),
                &number(i % BAR + 1),
                GRID,
                1,
                ink(fill, rgb565(if active { color.ink } else { rack::MUTED })),
            );
            if muted {
                frame.text(
                    Point::new(x + 68, y + 5),
                    "MUTE",
                    LEGEND,
                    1,
                    ink(fill, rgb565(rack::MUTED)),
                );
            } else {
                let lens = if !active {
                    color.scope.grid
                } else if channel == 2 {
                    wavegraph_ui::palette::TR808_KEYS[usize::from(i % BAR / 4)]
                } else {
                    color.scope.trace
                };
                let lamp = Led {
                    origin: wavegraph_ui::Point::new(x + 73, y + 7),
                    width: 23,
                    rim: rgb565(rack::INK),
                    lens: rgb565(lens),
                    core: (active && step.velocity >= 100).then_some(rgb565(color.scope_peak)),
                };
                let Ok(()) = lamp.paint(&mut Embedded::new(&mut *frame));
            }
            let mut note = [0; 4];
            if let Some(pitch) = step.first {
                let ink_color = rgb565(if active { color.accent } else { rack::MUTED });
                if channel < 2 {
                    frame.text(
                        Point::new(x + 8, y + 20),
                        note_name(Some(pitch), &mut note),
                        HEADING,
                        1,
                        ink(fill, ink_color),
                    );
                } else {
                    let lanes = if channel == 2 {
                        &wavegraph_808::Voice::LANES
                    } else {
                        &wavegraph_909::Voice::LANES
                    };
                    let mut line = String::<16>::new();
                    for (v, (_, label)) in lanes.iter().enumerate() {
                        if step.drums & (1 << v) == 0 {
                            continue;
                        }
                        if line.len() + label.len() + 1 > 15 {
                            let _ = line.push('+');
                            break;
                        }
                        if !line.is_empty() {
                            let _ = line.push(' ');
                        }
                        let _ = line.push_str(label);
                    }
                    frame.text(
                        Point::new(x + 7, y + 21),
                        &line,
                        if line.len() < 14 { HEADING } else { LEGEND },
                        1,
                        ink(fill, ink_color),
                    );
                }
            } else {
                frame.text(
                    Point::new(x + 8, y + 21),
                    "REST",
                    LEGEND,
                    1,
                    ink(fill, rgb565(rack::MUTED)),
                );
            }
        }
        self.draw_playhead(frame, channel, None, playhead);
    }

    /// The edit cursor stays put while playback updates just two strips per step.
    pub(crate) fn draw_playhead(
        &self,
        frame: &mut Frame<'_>,
        channel: usize,
        previous: Option<u8>,
        next: Option<u8>,
    ) {
        if previous == next {
            return;
        }
        let phrase = &self.phrases[channel];
        for (step, lit) in [(previous, false), (next, true)] {
            let Some(step) = step.filter(|&s| s < phrase.bars * BAR) else {
                continue;
            };
            let bar = step / BAR;
            let selected = bar == phrase.cursor / BAR;
            let tab = if lit {
                rack::LEVEL
            } else if selected {
                rack::SELECTED_PLATE
            } else {
                rack::PLATE
            };
            frame.rect(
                TAB_X + i32::from(bar) * TAB_WIDTH + 5,
                TAB_Y + 24,
                72,
                3,
                rgb565(tab),
            );
            if selected {
                let (x, y) = cell(step);
                let fill = if lit {
                    rack::LEVEL
                } else if phrase.steps[usize::from(step)].first.is_some()
                    && self.mask(channel, phrase.slot) & (1 << step) == 0
                {
                    scheme(channel).surface
                } else {
                    rack::PLATE
                };
                frame.rect(x + 5, y + 35, 97, 3, rgb565(fill));
            }
        }
    }

    pub(crate) fn draw_queued(frame: &mut Frame<'_>, queued: bool) {
        let back = rgb565(rack::BACK);
        frame.rect(416, 36, 58, 24, back);
        if queued {
            frame.text(
                Point::new(420, 40),
                "QUEUED",
                HEADING,
                1,
                ink(back, rgb565(rack::HOT)),
            );
        }
    }
}

fn cell(step: u8) -> (i32, i32) {
    (
        LEFT + i32::from(step % 4) * COLUMN,
        TOP + i32::from(step % BAR / 4) * ROW,
    )
}

fn number(value: u8) -> String<2> {
    let mut digits = String::new();
    digits
        .push(char::from(b'0' + value / 10))
        .expect("two digits");
    digits
        .push(char::from(b'0' + value % 10))
        .expect("two digits");
    digits
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn step_mutes_are_per_channel_per_clip_and_rests_stay_empty() {
        let mut page = PatternPage::default();
        page.toggle(0);
        assert_eq!(page.mask(0, 0), 1);
        page.toggle(1);
        assert_eq!(page.mask(1, 0), 0);
        page.select(0, 1);
        assert_eq!(page.mask(0, 1), 0);
        page.select(0, 0);
        assert_eq!(page.mask(0, 0), 1);
        assert!(page.touch(0, LEFT + 4, TOP + 4));
        assert_eq!(page.mask(0, 0), 0);
        assert!(!page.touch(0, LEFT + COLUMN - 1, TOP + 6));
        assert!(page.touch(0, TAB_X + TAB_WIDTH + 4, TAB_Y + 4));
        assert_eq!(page.phrases[0].cursor, 16);
        page.turn_step(0, i8::MAX);
        assert_eq!(page.phrases[0].cursor, 63);
        page.turn_bar(0, i8::MIN);
        assert_eq!(page.phrases[0].cursor, 15);
    }
}
