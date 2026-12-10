//! Scene launch matrix and bar-based take recorder.
#![allow(
    clippy::arithmetic_side_effects,
    reason = "Four scenes and eight bar cells fit the 20-by-15 character grid."
)]

use super::{InstrumentStyle, Labels, Motion, TextGrid};
use crate::sequencer::{SeqPage, Sequencer, song::MAX_BARS};
use wavegraph_ui::{embedded::rgb565, palette::rack};

pub(super) fn paint(
    text: &mut TextGrid,
    labels: &Labels,
    motion: &Motion,
    theme: &InstrumentStyle,
) {
    let seq = &labels.seq;
    let jam = &seq.jam;
    let progress = motion.song;
    let (ink, muted, accent) = (theme.ink, theme.muted, theme.accent);
    let take_page = seq.page == Some(SeqPage::Take);
    text.text(
        0,
        0,
        if take_page {
            b"JAM / TAKE  "
        } else {
            b"JAM / SCENES"
        },
        ink,
    );
    text.text(15, 0, labels.channel.label(), muted);
    text.text(
        0,
        1,
        if seq.transport.playing() {
            b"PLAY"
        } else {
            b"STOP"
        },
        if seq.transport.playing() {
            rgb565(rack::LIVE)
        } else {
            muted
        },
    );
    text.number(5, 1, 3, u32::from(seq.transport.bpm), ink);
    text.text(9, 1, b"BPM", muted);
    if take_page {
        take(text, seq, theme);
        return;
    }

    text.text(0, 3, b"SCENE   C1 C2 C3 C4", muted);
    let pending = jam.pending(progress);
    for (id, scene) in (0_u8..).zip(&jam.song.scenes) {
        let row = 4 + usize::from(id);
        let active = Some(id) == progress.active;
        let queued = Some(id) == pending;
        let state = match (active, queued) {
            (true, true) => b"LIVE >",
            (true, false) => b"LIVE  ",
            (false, true) => b"NEXT  ",
            (false, false) => b"      ",
        };
        text.text(0, row, [b'A'.saturating_add(id)], ink);
        text.text(
            2,
            row,
            state,
            if active { rgb565(rack::LIVE) } else { accent },
        );
        for ((x, slot), enabled) in [8, 11, 14, 17]
            .into_iter()
            .zip(scene.slots())
            .zip(scene.enabled())
        {
            let color = if enabled { ink } else { muted };
            text.text(x, row, if enabled { b" " } else { b"-" }, color);
            text.number(x + 1, row, 2, u32::from(slot) + 1, color);
        }
    }
    text.text(0, 8, b"- MUTE   SELECT TAKE", muted);
    let save = seq.save.label();
    text.text(
        0,
        9,
        if save.is_empty() {
            "                    "
        } else {
            save
        },
        muted,
    );

    text.text(0, 10, b"TAKE", ink);
    let (mode, color) = if progress.recording {
        (b"RECORDING ", rgb565(rack::PEAK))
    } else if jam.recording {
        (b"ARMED     ", rgb565(rack::PEAK))
    } else if progress.playing_take {
        (b"REPLAY    ", rgb565(rack::LIVE))
    } else if jam.locked {
        (b"LOCKED    ", ink)
    } else {
        (b"FREE      ", muted)
    };
    text.text(6, 10, mode, color);
    text.text(0, 11, b"BAR", muted);
    if progress.recording || progress.playing_take {
        text.number(4, 11, 3, u32::from(progress.take_bar) + 1, ink);
    } else {
        text.text(4, 11, b" --", muted);
    }
    text.text(8, 11, b"/", muted);
    let bars = if progress.recording {
        MAX_BARS
    } else {
        jam.song.take.bars
    };
    text.number(10, 11, 3, u32::from(bars), ink);
    text.text(
        15,
        11,
        if progress.full { b"FULL" } else { b"    " },
        rgb565(rack::HOT),
    );

    text.text(0, 12, b"REC TAKE   K4 LOCK", muted);
    text.text(0, 13, b"F G A B  LAUNCH", ink);
    text.text(0, 14, b"SAVE+C4 D4 E4 F4 SET", muted);
}

/// Display the group of eight bars containing the cursor, two rows of four.
fn take(text: &mut TextGrid, seq: &Sequencer, theme: &InstrumentStyle) {
    let take = &seq.jam.song.take;
    let first = seq.take_bar & !7;
    text.text(0, 2, b"BARS", theme.muted);
    for offset in 0..8u8 {
        let bar = first.saturating_add(offset);
        let x = usize::from(offset % 4) * 5;
        let y = 3 + usize::from(offset / 4) * 2;
        if bar < take.bars {
            text.number(x, y, 3, u32::from(bar) + 1, theme.ink);
            let mark = take.launch(bar).map_or(b'-', |id| b'A'.saturating_add(id));
            text.text(x, y + 1, [b' ', b' ', mark], theme.accent);
        } else {
            text.text(x, y, b"   ", theme.muted);
            text.text(x, y + 1, b"   ", theme.muted);
        }
        if bar == seq.take_bar {
            text.highlight(y + 1, x..x + 3, theme.selected);
        }
    }
    text.text(0, 8, b"BAR", theme.muted);
    if take.bars == 0 {
        text.text(4, 8, b" --", theme.muted);
        text.text(0, 9, b"NO TAKE   ", theme.ink);
    } else {
        text.number(4, 8, 3, u32::from(seq.take_bar) + 1, theme.ink);
        if let Some(id) = take.launch(seq.take_bar) {
            text.text(0, 9, b"LAUNCH ", theme.ink);
            text.text(7, 9, [b'A'.saturating_add(id)], theme.accent);
        } else {
            text.text(0, 9, b"HOLD      ", theme.ink);
        }
    }
    text.text(8, 8, b"/", theme.muted);
    text.number(10, 8, 3, u32::from(take.bars), theme.ink);
    text.text(0, 11, b"K1 BAR    K2 MOVE", theme.muted);
    text.text(0, 12, b"K3 SCENE  K4 LENGTH", theme.muted);
    text.text(0, 13, b"SEL CLEAR  HOME JAM", theme.muted);
    let status = if seq.transport.playing() {
        "STOP TO EDIT        "
    } else if take.bars == 0 {
        "REC A TAKE ON JAM   "
    } else {
        seq.save.label()
    };
    text.text(
        0,
        14,
        if status.is_empty() {
            "                    "
        } else {
            status
        },
        theme.ink,
    );
}
