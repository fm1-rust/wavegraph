//! Each bass line owns its last recalled sound. The open menu captures input.

use super::{Bounds, Canvas, Editor, Panel, RackLayout, midi};
use wavegraph_303::{FactoryPreset, Waveform};
use wavegraph_core::Preset;
use wavegraph_ui::palette::rack;
use winit::keyboard::KeyCode;

const WIDTH: f32 = 348.;
const ROW: f32 = 34.;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct PresetMenu {
    track: usize,
    cursor: usize,
    selected: Option<FactoryPreset>,
}

impl RackLayout {
    pub(super) fn preset_button(&self, t: usize) -> Bounds {
        let offset = if self.collapsed(t) { 20. } else { 23. };
        Bounds::new(34., self.top(t) + offset, 82., 15.)
    }
}

impl PresetMenu {
    pub(crate) fn bounds(self, panel: &Panel) -> Bounds {
        let b = panel.artwork.preset_button(self.track);
        let fit = panel.layout.face_fit(self.track);
        let (x, top) = fit.to_surface(b.x.into(), b.y.into());
        let bottom = top + fit.scale() * f64::from(b.height);
        let window = panel.layout.window_bounds();
        let height = ROW * FactoryPreset::ALL.len() as f32;
        let y = if bottom as f32 + height <= window.height {
            bottom as f32
        } else {
            (top as f32 - height).max(0.)
        };
        Bounds::new(
            (x as f32).clamp(0., (window.width - WIDTH).max(0.)),
            y,
            WIDTH,
            height,
        )
    }

    fn hit(self, panel: &Panel, x: f32, y: f32) -> Option<usize> {
        let b = self.bounds(panel);
        b.contains(x, y).then(|| ((y - b.y) / ROW) as usize)
    }

    /// Paint once in menu-local coordinates for the overlay texture.
    pub(crate) fn draw(self, c: &mut impl Canvas) {
        for (i, preset) in FactoryPreset::ALL.into_iter().enumerate() {
            let y = ROW * i as f32;
            let focused = i == self.cursor;
            c.rect(
                0.,
                y,
                WIDTH,
                ROW,
                if focused { rack::EDGE } else { rack::PLATE },
            );
            c.rect(0., y + ROW - 1., WIDTH, 1., rack::BACK);
            if self.selected == Some(preset) {
                c.circle(9., y + 10., 2.7, rack::LEVEL);
            }
            if focused {
                c.rect(0., y, 2., ROW - 1., rack::LEVEL);
            }
            c.text(17., y + 2., 13., preset.name(), rack::TEXT);
            c.text(17., y + 18., 11., preset.description(), rack::MUTED);
        }
    }
}

impl Panel {
    pub(super) fn draw_preset_button(&self, c: &mut impl Canvas, track: usize) {
        let b = self.artwork.preset_button(track);
        let label = self.bass[track]
            .preset
            .as_ref()
            .map_or("PRESETS", Preset::name);
        c.rect(b.x, b.y, b.width, b.height, rack::BACK);
        c.text(b.x + 4., b.y + 1., 10., label, rack::TEXT);
        let x = b.x + b.width - 9.;
        let y = b.y + 6.;
        c.triangle((x - 3., y), (x + 3., y), (x, y + 4.), rack::LEVEL);
    }

    pub(super) fn open_preset_menu(&mut self, track: usize) {
        let selected = self.bass[track].preset;
        let cursor = FactoryPreset::ALL
            .iter()
            .position(|&p| Some(p) == selected)
            .unwrap_or(0);
        self.preset_menu = Some(PresetMenu {
            track,
            cursor,
            selected,
        });
    }

    pub(crate) fn hover_preset(&mut self, x: f32, y: f32) -> bool {
        let Some(mut menu) = self.preset_menu else {
            return false;
        };
        let Some(i) = menu.hit(self, x, y) else {
            return false;
        };
        if i == menu.cursor {
            return false;
        }
        menu.cursor = i;
        self.preset_menu = Some(menu);
        true
    }

    pub(super) fn press_preset_menu(&mut self, x: f32, y: f32, editor: &Editor) -> bool {
        let menu = self.preset_menu.take().expect("open preset menu");
        if let Some(i) = menu.hit(self, x, y) {
            self.recall_preset(menu.track, FactoryPreset::ALL[i], editor);
            return true;
        }
        false
    }

    pub(super) fn preset_key(&mut self, key: KeyCode, editor: &Editor) -> bool {
        let Some(menu) = self.preset_menu.as_mut() else {
            if key == KeyCode::KeyP && self.selected.track < 2 {
                self.open_preset_menu(self.selected.track);
                return true;
            }
            return false;
        };
        match key {
            KeyCode::ArrowUp => menu.cursor = menu.cursor.saturating_sub(1),
            KeyCode::ArrowDown => menu.cursor = (menu.cursor + 1).min(FactoryPreset::ALL.len() - 1),
            KeyCode::Enter | KeyCode::NumpadEnter => {
                let (t, preset) = (menu.track, FactoryPreset::ALL[menu.cursor]);
                self.preset_menu = None;
                self.recall_preset(t, preset, editor);
            }
            KeyCode::Escape => self.preset_menu = None,
            _ => (),
        }
        true
    }

    fn recall_preset(&mut self, t: usize, preset: FactoryPreset, editor: &Editor) {
        if let Err(err) = self
            .devices
            .load_bass_preset(t, preset, editor, self.layout)
        {
            self.error = Some(err.to_string());
            return;
        }
        let p = preset.patch();
        let track = &mut self.tracks[t];
        track.square = p.waveform == Waveform::Square;
        track.muffler = p.muffler as u8;
        let values = [
            64,
            midi((f32::from(p.cutoff_hz) / 62.5).log2() / 7.),
            midi(f32::from(p.resonance) / 100.),
            midi(f32::from(p.env_semitones) / 72.),
            midi((f32::from(p.decay) / 100. - 0.05) / 1.95),
            midi(f32::from(p.accent) / 100.),
            midi(f32::from(p.overdrive) / 36.),
        ];
        for (knob, value) in track.knobs.iter_mut().zip(values) {
            knob.value = value;
        }
        self.bass[t].preset = Some(preset);
        self.error = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wavegraph::{Host, OutputMode, RACK_3389};

    #[test]
    fn picker_targets_the_clicked_face_after_resize_and_consumes_modal_input()
    -> Result<(), Box<dyn core::error::Error>> {
        let (host, mut editor) = Host::start_with_editor(RACK_3389, 122, OutputMode::Headless)?;
        let mut panel = Panel::new(&editor)?;
        panel.set_shell_size(1540., 980.);
        let before = editor.patterns().to_vec();
        let untouched = panel.tracks[0].knobs[1].value;
        let button = panel.artwork.preset_button(1);
        let (x, y) = panel
            .layout
            .face_fit(1)
            .to_surface((button.x + 2.).into(), (button.y + 2.).into());
        panel.press(x as f32, y as f32, false, &mut editor);
        let b = panel.preset_menu.expect("second bass menu").bounds(&panel);
        let row = FactoryPreset::ALL
            .iter()
            .position(|p| *p == FactoryPreset::DevilDrive)
            .expect("factory sound");
        panel.press(b.x + 8., b.y + ROW * (row as f32 + 0.5), false, &mut editor);
        assert_eq!(panel.bass[1].preset, Some(FactoryPreset::DevilDrive));
        assert_eq!(panel.tracks[1].muffler, 2);
        assert!(!panel.tracks[1].square);
        assert_eq!(panel.tracks[1].knobs[6].value, midi(28. / 36.));
        assert_eq!(panel.bass[0].preset, None);
        assert_eq!(panel.tracks[0].knobs[1].value, untouched);

        panel.press(x as f32, y as f32, false, &mut editor);
        panel.key(KeyCode::ArrowUp, false, &mut editor);
        panel.key(KeyCode::Escape, false, &mut editor);
        assert_eq!(panel.bass[1].preset, Some(FactoryPreset::DevilDrive));
        panel.press(x as f32, y as f32, false, &mut editor);
        panel.key(KeyCode::ArrowUp, false, &mut editor);
        panel.key(KeyCode::Enter, false, &mut editor);
        assert_eq!(panel.bass[1].preset, Some(FactoryPreset::AcidPluck));
        assert!(panel.tracks[1].square);
        assert_eq!(editor.patterns(), before);
        panel.open_preset_menu(0);
        panel.press(3., 3., false, &mut editor);
        assert!(panel.preset_menu.is_none());
        assert_eq!(panel.bass[0].preset, None);
        panel.key(KeyCode::KeyP, false, &mut editor);
        panel.key(KeyCode::ArrowDown, false, &mut editor);
        panel.key(KeyCode::Enter, false, &mut editor);
        assert_eq!(panel.bass[0].preset, Some(FactoryPreset::Harmony));
        assert_eq!(panel.bass[1].preset, Some(FactoryPreset::AcidPluck));
        assert_eq!(editor.patterns(), before);
        host.shutdown()?;
        Ok(())
    }
}
