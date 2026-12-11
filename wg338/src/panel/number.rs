//! The transport and all four loop counters share one display and input model.
use super::{Bounds, Canvas, Editor, Panel};
use winit::keyboard::{KeyCode, ModifiersState};

pub(super) const TEMPO: Bounds = Bounds::new(222., 22., 87., 35.);
pub(super) const SHUFFLE: Bounds =
    Bounds::new(TEMPO.x + TEMPO.width + 7., TEMPO.y, 85., TEMPO.height);
const RED: u32 = 0xff695a;
const DIM: u32 = 0x402026;
const GLASS: u32 = 0x211215;
const MASKS: [u8; 10] = [0x3f, 0x06, 0x5b, 0x4f, 0x66, 0x6d, 0x7d, 0x07, 0x7f, 0x6f];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Target {
    Tempo,
    Shuffle,
    LoopStart,
    LoopEnd,
    Steps { track: usize, slot: u8 },
}

impl Target {
    pub(super) fn range(self) -> core::ops::RangeInclusive<u16> {
        match self {
            Self::Tempo => 30..=300,
            Self::Shuffle => 0..=u16::from(wavegraph_sequencer::Shuffle::MAX),
            Self::LoopStart | Self::LoopEnd => 1..=u16::from(wavegraph_sequencer::song::MAX_BARS),
            Self::Steps { .. } => 1..=64,
        }
    }
    fn places(self) -> usize {
        if matches!(self, Self::Tempo | Self::Shuffle) {
            3
        } else {
            2
        }
    }
    fn coarse(self) -> i16 {
        match self {
            Self::Tempo | Self::Shuffle => 10,
            Self::LoopStart | Self::LoopEnd => 8,
            Self::Steps { .. } => 16,
        }
    }
}

#[derive(Clone, Copy, Default, Debug, Eq, PartialEq)]
pub(super) struct Digits {
    chars: [u8; 3],
    len: u8,
    cursor: u8,
    selected: bool,
}

impl Digits {
    fn new(value: u16) -> Self {
        let mut result = Self::default();
        if value >= 100 {
            result.insert((value / 100) as u8, 3);
        }
        if value >= 10 {
            result.insert((value / 10 % 10) as u8, 3);
        }
        result.insert((value % 10) as u8, 3);
        result.selected = true;
        result
    }

    fn insert(&mut self, n: u8, max: usize) {
        if self.selected {
            self.len = 0;
            self.cursor = 0;
            self.selected = false;
        }
        if usize::from(self.len) < max {
            let i = usize::from(self.cursor);
            self.chars.copy_within(i..usize::from(self.len), i + 1);
            self.chars[i] = n;
            self.cursor += 1;
            self.len += 1;
        }
    }
    fn delete(&mut self, back: bool) {
        if self.selected {
            self.len = 0;
            self.cursor = 0;
            self.selected = false;
            return;
        }
        if back {
            if self.cursor == 0 {
                return;
            }
            self.cursor -= 1;
        } else if self.cursor == self.len {
            return;
        }
        let i = usize::from(self.cursor);
        self.chars.copy_within(i + 1..usize::from(self.len), i);
        self.len -= 1;
    }
    fn value(self) -> Option<u16> {
        (self.len > 0).then(|| {
            self.chars[..usize::from(self.len)]
                .iter()
                .fold(0, |v, &d| v * 10 + u16::from(d))
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct NumberEdit {
    pub(super) target: Target,
    pub(super) digits: Digits,
}

fn display(b: Bounds) -> Bounds {
    Bounds::new(b.x + 21., b.y, b.width - 21., b.height)
}

pub(super) fn paint(
    c: &mut impl Canvas,
    b: Bounds,
    target: Target,
    value: u16,
    edit: Option<Digits>,
    range: core::ops::RangeInclusive<u16>,
) {
    let mut cells = [None; 3];
    let places = target.places();
    let digits = edit.unwrap_or_else(|| Digits::new(value));
    let start = places - usize::from(digits.len);
    for (i, &n) in digits.chars[..usize::from(digits.len)].iter().enumerate() {
        cells[start + i] = Some(n);
    }
    if edit.is_none() && matches!(target, Target::LoopStart | Target::LoopEnd) && start == 1 {
        cells[0] = Some(0);
    }
    for up in [true, false] {
        let h = (b.height - 2.) * 0.5;
        let y = if up { b.y } else { b.y + h + 2. };
        c.rect(b.x, y, 18., h, 0x46474a);
        let cx = b.x + 9.;
        let cy = y + h * 0.5;
        c.rect(cx - 3.5, cy - 0.8, 7., 1.6, 0xe6e4dd);
        if up {
            c.rect(cx - 0.8, cy - 3.5, 1.6, 7., 0xe6e4dd);
        }
    }
    let glass = display(b);
    c.rect(
        glass.x,
        glass.y,
        glass.width,
        glass.height,
        if edit.is_some() { RED } else { 0x534348 },
    );
    c.rect(
        glass.x + 1.,
        glass.y + 1.,
        glass.width - 2.,
        glass.height - 2.,
        GLASS,
    );
    let scale = ((glass.width - 9.) / (places as f32 * 15. - 3.)).min((glass.height - 9.) / 21.);
    let left = glass.x + (glass.width - (places as f32 * 15. - 3.) * scale) * 0.5;
    let top = glass.y + (glass.height - 21. * scale) * 0.5;
    let segments = [
        (2., 0., 8., 2.),
        (10., 2., 2., 7.5),
        (10., 11., 2., 8.),
        (2., 19., 8., 2.),
        (0., 11., 2., 8.),
        (0., 2., 2., 7.5),
        (2., 9.5, 8., 2.),
    ];
    for (i, n) in cells[..places].iter().enumerate() {
        let mask = n.map_or(0, |n| MASKS[usize::from(n)]);
        let x = left + i as f32 * 15. * scale;
        for (s, &(dx, dy, w, h)) in segments.iter().enumerate() {
            c.rect(
                x + dx * scale,
                top + dy * scale,
                w * scale,
                h * scale,
                if mask & (1 << s) != 0 { RED } else { DIM },
            );
        }
    }
    if edit.is_some() {
        let color = if digits.value().is_some_and(|v| range.contains(&v)) {
            0xffa59a
        } else {
            0xf53e37
        };
        if digits.selected {
            c.rect(
                left + start as f32 * 15. * scale,
                glass.y + glass.height - 3.,
                (f32::from(digits.len) * 15. - 3.).max(1.) * scale,
                1.,
                color,
            );
        } else {
            let col = start + usize::from(digits.cursor);
            c.rect(
                (left + col as f32 * 15. * scale - 1.5).min(glass.x + glass.width - 2.),
                top,
                1.,
                21. * scale,
                color,
            );
        }
    }
}

impl Panel {
    pub(super) fn length_target(&self, t: usize) -> Target {
        Target::Steps {
            track: t,
            slot: self.visible_slot(t),
        }
    }
    pub(super) fn numeric_value(&self, target: Target, editor: &Editor) -> u16 {
        match target {
            Target::Tempo => editor.tempo(),
            Target::Shuffle => u16::from(editor.shuffle_amount()),
            Target::LoopStart | Target::LoopEnd => {
                let (first, last) = self.sync.loop_bars.bounds(self.take_bars(editor));
                u16::from(if target == Target::LoopStart {
                    first
                } else {
                    last
                })
            }
            Target::Steps { track, slot } => editor
                .slot_loop_steps(self.tracks[track].binding.voice, slot)
                .map_or_else(|| self.pattern(editor, track).steps.len() as u16, u16::from),
        }
    }
    pub(super) fn number_range(
        &self,
        target: Target,
        editor: &Editor,
    ) -> core::ops::RangeInclusive<u16> {
        match target {
            Target::LoopStart => 1..=self.numeric_value(Target::LoopEnd, editor),
            Target::LoopEnd => {
                let last = wavegraph_sequencer::song::LoopBars::WHOLE
                    .bounds(self.take_bars(editor))
                    .1;
                self.numeric_value(Target::LoopStart, editor)..=u16::from(last)
            }
            _ => target.range(),
        }
    }

    fn set_number(&mut self, target: Target, v: u16, editor: &mut Editor) {
        let result = match target {
            Target::Tempo => editor.set_tempo(v),
            Target::Shuffle => editor.set_shuffle_amount(v as u8),
            Target::LoopStart | Target::LoopEnd => {
                let (first, last) = self.sync.loop_bars.bounds(0);
                let bar = v as u8;
                let pair = if target == Target::LoopStart {
                    (bar, last)
                } else {
                    (first.min(bar), bar)
                };
                let region = wavegraph_sequencer::song::LoopBars::new(pair.0, pair.1)
                    .expect("validated loop locators");
                self.set_loop(self.sync.loop_enabled, region, editor)
            }
            Target::Steps { track, slot } => {
                editor.set_slot_loop_steps(self.tracks[track].binding.voice, slot, v as u8)
            }
        };
        self.error = result.err().map(|e| e.to_string());
    }

    fn number_at(&self, x: f32, y: f32) -> Option<(Target, Bounds, f32, f32)> {
        for (target, b) in [(Target::Tempo, TEMPO), (Target::Shuffle, SHUFFLE)] {
            if b.contains(x, y) {
                return Some((target, b, x, y));
            }
        }
        for (target, end) in [(Target::LoopStart, false), (Target::LoopEnd, true)] {
            let b = self.layout.loop_counter(end);
            if b.contains(x, y) {
                return Some((target, b, x, y));
            }
        }
        let (t, (x, y)) = self.layout.face_at(x, y)?;
        let b = self.artwork.bank_length(t);
        b.contains(x, y).then(|| (self.length_target(t), b, x, y))
    }
    pub(crate) fn number_cursor(&self, x: f32, y: f32) -> bool {
        self.number_at(x, y)
            .is_some_and(|(_, b, x, y)| display(b).contains(x, y))
    }
    pub(crate) fn finish_number(&mut self, editor: &mut Editor) -> bool {
        let Some(edit) = self.number_edit.take() else {
            return false;
        };
        if let Some(v) = edit
            .digits
            .value()
            .filter(|v| self.number_range(edit.target, editor).contains(v))
        {
            self.set_number(edit.target, v, editor);
        }
        true
    }
    pub(super) fn press_number(
        &mut self,
        x: f32,
        y: f32,
        shift: bool,
        editor: &mut Editor,
    ) -> bool {
        let Some((target, b, x, y)) = self.number_at(x, y) else {
            return false;
        };
        self.finish_number(editor);
        let current = self.numeric_value(target, editor);
        if display(b).contains(x, y) {
            self.number_edit = Some(NumberEdit {
                target,
                digits: Digits::new(current),
            });
        } else {
            let delta = if shift { target.coarse() } else { 1 };
            let v = current.saturating_add_signed(if y < b.y + b.height * 0.5 {
                delta
            } else {
                -delta
            });
            let range = self.number_range(target, editor);
            self.set_number(target, v.clamp(*range.start(), *range.end()), editor);
        }
        true
    }
    pub(super) fn number_key(
        &mut self,
        key: KeyCode,
        mods: ModifiersState,
        editor: &mut Editor,
    ) -> bool {
        use KeyCode::*;
        let Some(edit) = self.number_edit else {
            return false;
        };
        let target = edit.target;
        let range = self.number_range(target, editor);
        let d = &mut self
            .number_edit
            .as_mut()
            .expect("active number editor")
            .digits;
        match key {
            Escape => self.number_edit = None,
            Enter | NumpadEnter | Tab => {
                if d.value().is_some_and(|v| range.contains(&v)) {
                    self.finish_number(editor);
                }
            }
            KeyA if mods.control_key() || mods.super_key() => d.selected = true,
            Backspace | Delete => d.delete(key == Backspace),
            Home | End | ArrowLeft | ArrowRight => {
                d.cursor = match key {
                    Home => 0,
                    End => d.len,
                    ArrowLeft if d.selected => 0,
                    ArrowRight if d.selected => d.len,
                    ArrowLeft => d.cursor.saturating_sub(1),
                    _ => (d.cursor + 1).min(d.len),
                };
                d.selected = false;
            }
            ArrowUp | ArrowDown => {
                let v = d.value().unwrap_or(*range.start());
                let step = if mods.shift_key() { target.coarse() } else { 1 };
                let n = v
                    .saturating_add_signed(if key == ArrowUp { step } else { -step })
                    .clamp(*range.start(), *range.end());
                *d = Digits::new(n);
            }
            _ if !mods.intersects(
                ModifiersState::CONTROL | ModifiersState::SUPER | ModifiersState::ALT,
            ) =>
            {
                let digit = match key {
                    Digit0 | Numpad0 => 0,
                    Digit1 | Numpad1 => 1,
                    Digit2 | Numpad2 => 2,
                    Digit3 | Numpad3 => 3,
                    Digit4 | Numpad4 => 4,
                    Digit5 | Numpad5 => 5,
                    Digit6 | Numpad6 => 6,
                    Digit7 | Numpad7 => 7,
                    Digit8 | Numpad8 => 8,
                    Digit9 | Numpad9 => 9,
                    _ => return true,
                };
                d.insert(digit, target.places());
            }
            _ => (),
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wavegraph::{Host, OutputMode, RACK_3389};

    #[test]
    fn typed_tempo_can_be_replaced_corrected_committed_and_cancelled()
    -> Result<(), Box<dyn core::error::Error>> {
        let (host, mut editor) = Host::start_with_track_banks(
            RACK_3389,
            122,
            OutputMode::Headless,
            crate::patterns::banks(),
        )?;
        let mut p = Panel::new(&editor)?;
        let mods = ModifiersState::empty();
        let entry = |p: &mut Panel, e: &mut Editor| p.press(TEMPO.x + 36., TEMPO.y + 8., false, e);
        entry(&mut p, &mut editor);
        for key in [
            KeyCode::Digit1,
            KeyCode::Numpad3,
            KeyCode::Digit9,
            KeyCode::Backspace,
            KeyCode::Digit7,
        ] {
            p.key(key, mods, &mut editor);
        }
        assert_eq!(editor.tempo(), 122);
        p.key(KeyCode::Enter, mods, &mut editor);
        assert_eq!(editor.tempo(), 137);
        entry(&mut p, &mut editor);
        for key in [KeyCode::ArrowUp, KeyCode::Digit9, KeyCode::Escape] {
            p.key(key, mods, &mut editor);
        }
        assert_eq!(editor.tempo(), 137);
        entry(&mut p, &mut editor);
        p.key(KeyCode::Digit0, mods, &mut editor);
        p.key(KeyCode::Enter, mods, &mut editor);
        assert!(p.editing_number());
        p.press(7., 4., false, &mut editor);
        assert!(!p.editing_number());
        assert_eq!(editor.tempo(), 137);
        p.press(TEMPO.x + 4., TEMPO.y + 2., true, &mut editor);
        assert_eq!(editor.tempo(), 147);
        host.shutdown()?;
        Ok(())
    }

    #[test]
    fn a_folded_bank_keeps_its_length_editor_next_to_its_keys()
    -> Result<(), Box<dyn core::error::Error>> {
        let (host, mut editor) = Host::start_with_track_banks(
            RACK_3389,
            122,
            OutputMode::Headless,
            crate::patterns::banks(),
        )?;
        let mut panel = Panel::new(&editor)?;
        panel.toggle_fold(1);
        panel.set_shell_size(1580., 910.);
        let bank = panel.artwork.bank_panel(1);
        let counter = panel.artwork.bank_length(1);
        let key = panel.artwork.bank_key(1, 15);
        assert!(key.x + key.width < counter.x && bank.contains(counter.x, counter.y));
        let fit = panel.layout.face_fit(1);
        let (x, y) = fit.to_surface((counter.x + 35.).into(), (counter.y + 10.).into());
        assert!(panel.number_cursor(x as f32, y as f32));
        panel.press(x as f32, y as f32, false, &mut editor);
        let mods = ModifiersState::empty();
        for key in [KeyCode::Digit1, KeyCode::Digit3, KeyCode::Enter] {
            panel.key(key, mods, &mut editor);
        }
        let node = panel.pattern(&editor, 1).node;
        assert_eq!(editor.slot_loop_steps(node, 0), Some(13));
        assert!(panel.layout.collapsed(1));
        host.shutdown()?;
        Ok(())
    }

    #[test]
    fn loop_locators_share_the_number_editor_and_cannot_cross()
    -> Result<(), Box<dyn core::error::Error>> {
        use Target::{LoopEnd, LoopStart};
        let (host, mut editor) = Host::start_with_track_banks(
            RACK_3389,
            122,
            OutputMode::Headless,
            crate::patterns::banks(),
        )?;
        let mut p = Panel::new(&editor)?;
        let start = p.layout.loop_counter(false);
        let end = p.layout.loop_counter(true);
        let latch = p.layout.loop_latch();
        let mods = ModifiersState::empty();
        assert!(!p.sync.loop_enabled);
        p.press(end.x + 32., end.y + 12., false, &mut editor);
        for key in [KeyCode::Digit4, KeyCode::Enter] {
            p.key(key, mods, &mut editor);
        }
        p.press(start.x + 6., start.y + 6., false, &mut editor);
        assert_eq!(p.numeric_value(LoopStart, &editor), 2);
        assert_eq!(p.numeric_value(LoopEnd, &editor), 4);
        p.press(start.x + 32., start.y + 12., false, &mut editor);
        for key in [KeyCode::Digit5, KeyCode::Enter] {
            p.key(key, mods, &mut editor);
        }
        assert!(p.editing_number());
        p.key(KeyCode::Escape, mods, &mut editor);
        assert_eq!(p.numeric_value(LoopStart, &editor), 2);
        assert!(!p.sync.loop_enabled);
        p.press(latch.x + 8., latch.y + 8., false, &mut editor);
        assert!(p.sync.loop_enabled);
        p.press(latch.x + 8., latch.y + 8., false, &mut editor);
        assert!(!p.sync.loop_enabled);
        assert_eq!(p.sync.loop_bars.bounds(0), (2, 4));
        host.shutdown()?;
        Ok(())
    }

    #[test]
    fn length_edits_address_one_slot_and_keep_steps_beyond_the_loop()
    -> Result<(), Box<dyn core::error::Error>> {
        let (host, mut editor) = Host::start_with_track_banks(
            RACK_3389,
            122,
            OutputMode::Headless,
            crate::patterns::banks(),
        )?;
        let mut p = Panel::new(&editor)?;
        let t = 1;
        let node = p.tracks[t].binding.voice;
        let alt = p.tracks[0].binding.voice;
        let short = (0..16)
            .find(|&s| editor.slot_loop_steps(node, s) == Some(16))
            .expect("factory single bar");
        let initial = editor.slot_loop_steps(alt, short);
        p.select_bank_slot(&mut editor, t, short);
        let b = p.artwork.bank_length(t);
        let (x, y) = p
            .layout
            .face_fit(t)
            .to_surface((b.x + 40.).into(), (b.y + 8.).into());
        for (pass, steps) in [64, 5, 64].into_iter().enumerate() {
            p.press(x as f32, y as f32, false, &mut editor);
            let keys: &[_] = if steps == 64 {
                &[KeyCode::Digit6, KeyCode::Digit4]
            } else {
                &[KeyCode::Digit5]
            };
            for &key in keys {
                p.key(key, ModifiersState::empty(), &mut editor);
            }
            // Commit on focus loss and perform the clicked control in the same gesture.
            p.press(TEMPO.x + 3., TEMPO.y + 3., false, &mut editor);
            assert_eq!(editor.slot_loop_steps(node, short), Some(steps));
            if pass == 0 {
                editor.set_slot_step(
                    node,
                    short,
                    63,
                    &[wavegraph::Note {
                        number: 48,
                        velocity: 99,
                    }],
                )?;
            }
            assert_eq!(
                editor.slot_pattern(node, short).expect("slot").steps[63][0].number,
                48
            );
        }
        assert_eq!(editor.tempo(), 125);
        assert_eq!(editor.slot_loop_steps(alt, short), initial);
        assert!(editor.set_slot_loop_steps(node, short, 0).is_err());
        assert!(editor.set_slot_loop_steps(node, short, 65).is_err());
        assert!(editor.set_slot_loop_steps(node, 255, 7).is_err());
        let other = if short == 0 { 1 } else { 0 };
        let saved = editor.slot_loop_steps(node, other);
        p.press(x as f32, y as f32, false, &mut editor);
        p.key(KeyCode::Digit7, ModifiersState::empty(), &mut editor);
        p.show_bank(&editor, t, other, 0);
        assert!(!p.editing_number());
        assert_eq!(editor.slot_loop_steps(node, other), saved);
        host.shutdown()?;
        Ok(())
    }
}
