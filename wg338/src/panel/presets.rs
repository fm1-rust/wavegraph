//! The open menu browses sounds. A selected, closed picker auditions them directly.

use super::{Bounds, Canvas, Editor, Panel, RackLayout};
use wavegraph_303::FactoryPreset;
use wavegraph_core::Preset;
use wavegraph_ui::palette::rack;
use winit::keyboard::KeyCode;

const WIDTH: f32 = 348.;
const ROW: f32 = 34.;

#[derive(Clone, Copy, Default, Debug, Eq, PartialEq)]
pub(crate) enum PresetPicker {
    #[default]
    Idle,
    Open(PresetMenu),
    Selected(usize),
}

impl PresetPicker {
    pub(crate) fn menu(self) -> Option<PresetMenu> {
        match self {
            Self::Open(menu) => Some(menu),
            _ => None,
        }
    }

    pub(super) fn selected(self, track: usize) -> bool {
        self == Self::Selected(track)
    }
}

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
    fn new(track: usize, selected: Option<FactoryPreset>) -> Self {
        let cursor = FactoryPreset::ALL
            .iter()
            .position(|&p| Some(p) == selected)
            .unwrap_or(0);
        Self {
            track,
            cursor,
            selected,
        }
    }

    fn move_cursor(&mut self, down: bool) {
        self.cursor = if down {
            (self.cursor + 1).min(FactoryPreset::ALL.len() - 1)
        } else {
            self.cursor.saturating_sub(1)
        };
    }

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
        let (fill, ink, arrow) = if self.preset_picker.selected(track) {
            c.text(
                b.x + b.width + 2.,
                b.y + b.height - 10.,
                9.,
                "SELECTED",
                rack::BACK,
            );
            (rack::LEVEL, rack::BACK, rack::BACK)
        } else {
            (rack::BACK, rack::TEXT, rack::LEVEL)
        };
        c.rect(b.x, b.y, b.width, b.height, fill);
        c.text(b.x + 4., b.y + 1., 10., label, ink);
        let x = b.x + b.width - 9.;
        let y = b.y + 6.;
        c.triangle((x - 3., y), (x + 3., y), (x, y + 4.), arrow);
    }

    pub(super) fn open_preset_menu(&mut self, track: usize) {
        self.preset_picker = PresetPicker::Open(PresetMenu::new(track, self.bass[track].preset));
    }

    /// Return whether a faceplate's selected indicator needs repainting.
    pub(crate) fn blur_preset_picker(&mut self) -> bool {
        matches!(
            core::mem::take(&mut self.preset_picker),
            PresetPicker::Selected(_)
        )
    }

    pub(crate) fn hover_preset(&mut self, x: f32, y: f32) -> bool {
        let PresetPicker::Open(mut menu) = self.preset_picker else {
            return false;
        };
        let Some(i) = menu.hit(self, x, y) else {
            return false;
        };
        if i == menu.cursor {
            return false;
        }
        menu.cursor = i;
        self.preset_picker = PresetPicker::Open(menu);
        true
    }

    pub(super) fn press_preset_menu(
        &mut self,
        menu: PresetMenu,
        x: f32,
        y: f32,
        editor: &Editor,
    ) -> bool {
        if let Some(i) = menu.hit(self, x, y) {
            self.recall_preset(menu.track, FactoryPreset::ALL[i], editor);
            return true;
        }
        self.preset_picker = PresetPicker::Idle;
        false
    }

    /// A handled key requests either a faceplate repaint or just an overlay redraw.
    pub(super) fn preset_key(&mut self, key: KeyCode, editor: &Editor) -> Option<bool> {
        use KeyCode::{
            ArrowDown, ArrowLeft, ArrowRight, ArrowUp, Enter, Escape, KeyP, NumpadEnter, Space, Tab,
        };
        use PresetPicker::{Idle, Open, Selected};
        let dirty = match (self.preset_picker, key) {
            (Idle, KeyP) if self.selected.track < 2 => {
                self.open_preset_menu(self.selected.track);
                false
            }
            (Idle, _) | (Selected(_), Space) => return None,
            (Open(mut menu), ArrowUp | ArrowDown) => {
                menu.move_cursor(key == ArrowDown);
                self.preset_picker = Open(menu);
                false
            }
            (Open(menu), Enter | NumpadEnter) => {
                self.recall_preset(menu.track, FactoryPreset::ALL[menu.cursor], editor);
                true
            }
            (Open(menu), Escape) => {
                self.preset_picker = if menu.selected.is_some() {
                    Selected(menu.track)
                } else {
                    Idle
                };
                menu.selected.is_some()
            }
            (Selected(track), ArrowUp | ArrowDown) => {
                let mut menu = PresetMenu::new(track, self.bass[track].preset);
                menu.move_cursor(key == ArrowDown);
                let next = FactoryPreset::ALL[menu.cursor];
                if Some(next) == menu.selected {
                    return Some(false);
                }
                self.recall_preset(track, next, editor);
                true
            }
            (Selected(track), KeyP | Enter | NumpadEnter) => {
                self.open_preset_menu(track);
                true
            }
            (Selected(_), Escape) => self.blur_preset_picker(),
            (Selected(_), Tab | ArrowLeft | ArrowRight) => {
                self.blur_preset_picker();
                return None;
            }
            _ => false,
        };
        Some(dirty)
    }

    fn recall_preset(&mut self, t: usize, preset: FactoryPreset, editor: &Editor) {
        if let Err(err) = self
            .devices
            .load_bass_preset(t, preset, editor, self.layout)
        {
            self.error = Some(err.to_string());
            return;
        }
        self.bass[t].preset = Some(preset);
        self.preset_picker = PresetPicker::Selected(t);
        self.error = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wavegraph::{ClipEvent, Host, MidiCommand, MidiMessage, OutputMode, RACK_3389};
    use wavegraph_303::{Message, Parameter, Program, Waveform};
    use wavegraph_core::parameter::ParameterOwner;
    use winit::keyboard::ModifiersState;

    #[test]
    fn preset_display_follows_the_sounding_clip_then_the_recalled_program()
    -> Result<(), Box<dyn core::error::Error>> {
        let mut banks = crate::patterns::banks();
        banks[0].clips[0].events = [
            MidiMessage::Control(Parameter::Cutoff.cc(), 119),
            MidiMessage::Control(Parameter::Waveform.cc(), 127),
        ]
        .map(|message| ClipEvent { tick: 0, message })
        .into();
        let source = RACK_3389.replace("ch=2 ", "ch=1 ");
        let (host, editor) =
            Host::start_with_track_banks(&source, 122, OutputMode::Headless, banks)?;
        let mut panel = Panel::new(&editor)?;
        // The two voices share a MIDI channel. A panel edit has one musical destination.
        let other = panel.tracks[1].knobs[2].midi_value();
        assert!(panel.cc(&editor, 0, Parameter::Resonance.cc(), 7));
        panel.wait_for_controls(&editor, |p| p.tracks[0].knobs[2].midi_value() == 7);
        assert_eq!(panel.tracks[1].knobs[2].midi_value(), other);
        for (alias, event) in [
            ("drums808", Message::Accent(0.25)),
            ("acid", Message::Reset),
            ("acid", Message::CutoffHz(f32::NAN)),
        ] {
            assert_eq!(
                editor
                    .set_303_parameter(alias, event)
                    .expect_err("invalid setting")
                    .kind(),
                std::io::ErrorKind::InvalidInput
            );
        }
        editor.control().send(MidiCommand::Play)?;
        panel.wait_for_controls(&editor, |p| p.tracks[0].knobs[1].midi_value() == 119);
        editor.set_303_parameter("acid", Message::Waveform(Waveform::Square))?;
        editor.set_303_parameter("acid", Message::Accent(0.12345))?;
        panel.wait_for_controls(&editor, |p| p.bass[0].performance.base().accent == 0.12345);
        assert_eq!(
            panel.bass[0].performance.owner(Parameter::Waveform),
            ParameterOwner::Clip
        );

        // A change and return can both arrive before the next displayed frame.
        for shape in [Waveform::Sawtooth, Waveform::Square] {
            editor.set_303_parameter("acid", Message::Waveform(shape))?;
        }
        panel.wait_for_controls(&editor, |p| {
            p.tracks[0].square
                && p.bass[0].performance.owner(Parameter::Waveform) == ParameterOwner::Manual
        });

        panel.recall_preset(0, FactoryPreset::DevilDrive, &editor);
        panel.wait_for_controls(&editor, |p| p.tracks[0].muffler == 2);
        assert_eq!(panel.tracks[0].knobs[1].midi_value(), 119);
        editor.control().send(MidiCommand::Stop)?;
        let base = Program::from(FactoryPreset::DevilDrive).midi_value(Parameter::Cutoff);
        panel.wait_for_controls(&editor, |p| p.tracks[0].knobs[1].midi_value() == base);
        host.shutdown()?;
        Ok(())
    }

    #[test]
    fn picker_targets_the_clicked_face_after_resize_and_consumes_modal_input()
    -> Result<(), Box<dyn core::error::Error>> {
        let (host, mut editor) = Host::start_with_editor(RACK_3389, 122, OutputMode::Headless)?;
        let mut panel = Panel::new(&editor)?;
        panel.set_shell_size(1540., 980.);
        let before = editor.patterns().to_vec();
        let untouched = panel.tracks[0].knobs[1].midi_value();
        let button = panel.artwork.preset_button(1);
        let (x, y) = panel
            .layout
            .face_fit(1)
            .to_surface((button.x + 2.).into(), (button.y + 2.).into());
        panel.press(x as f32, y as f32, false, &mut editor);
        let b = panel
            .preset_picker
            .menu()
            .expect("second bass menu")
            .bounds(&panel);
        let row = FactoryPreset::ALL
            .iter()
            .position(|p| *p == FactoryPreset::DevilDrive)
            .expect("factory sound");
        panel.press(b.x + 8., b.y + ROW * (row as f32 + 0.5), false, &mut editor);
        assert_eq!(panel.bass[1].preset, Some(FactoryPreset::DevilDrive));
        assert_eq!(panel.preset_picker, PresetPicker::Selected(1));
        panel.wait_for_controls(&editor, |p| p.tracks[1].muffler == 2);
        assert!(!panel.tracks[1].square);
        assert_eq!(
            panel.tracks[1].knobs[6].midi_value(),
            crate::panel::midi(28. / 36.)
        );
        assert_eq!(panel.bass[0].preset, None);
        assert_eq!(panel.tracks[0].knobs[1].midi_value(), untouched);

        assert!(!panel.key(KeyCode::ArrowDown, ModifiersState::empty(), &mut editor)); // Last sound.
        panel.key(KeyCode::ArrowUp, ModifiersState::SHIFT, &mut editor);
        assert_eq!(panel.bass[1].preset, Some(FactoryPreset::AcidPluck));
        assert_eq!(panel.preset_picker, PresetPicker::Selected(1));
        panel.wait_for_controls(&editor, |p| p.tracks[1].square);
        panel.key(KeyCode::ArrowDown, ModifiersState::empty(), &mut editor);
        assert_eq!(panel.bass[1].preset, Some(FactoryPreset::DevilDrive));
        assert_eq!(panel.tracks[0].knobs[1].midi_value(), untouched);
        assert_eq!(editor.patterns(), before);

        panel.key(KeyCode::Enter, ModifiersState::empty(), &mut editor);
        assert_eq!(
            panel.preset_picker.menu().expect("reopened picker").track,
            1
        );
        panel.key(KeyCode::ArrowUp, ModifiersState::empty(), &mut editor);
        panel.key(KeyCode::Escape, ModifiersState::empty(), &mut editor);
        assert_eq!(panel.preset_picker, PresetPicker::Selected(1));
        assert_eq!(panel.bass[1].preset, Some(FactoryPreset::DevilDrive));
        panel.press(x as f32, y as f32, false, &mut editor);
        panel.key(KeyCode::ArrowUp, ModifiersState::empty(), &mut editor);
        panel.key(KeyCode::Enter, ModifiersState::empty(), &mut editor);
        assert_eq!(panel.bass[1].preset, Some(FactoryPreset::AcidPluck));
        panel.wait_for_controls(&editor, |p| p.tracks[1].square);
        assert_eq!(editor.patterns(), before);
        panel.open_preset_menu(0);
        panel.press(3., 3., false, &mut editor);
        assert_eq!(panel.preset_picker, PresetPicker::Idle);
        assert_eq!(panel.bass[0].preset, None);
        panel.key(KeyCode::KeyP, ModifiersState::empty(), &mut editor);
        panel.key(KeyCode::ArrowDown, ModifiersState::empty(), &mut editor);
        panel.key(KeyCode::Enter, ModifiersState::empty(), &mut editor);
        assert_eq!(panel.bass[0].preset, Some(FactoryPreset::Harmony));
        assert_eq!(panel.bass[1].preset, Some(FactoryPreset::AcidPluck));
        assert_eq!(editor.patterns(), before);
        host.shutdown()?;
        Ok(())
    }

    #[test]
    fn closed_picker_releases_the_arrows_back_to_the_sequencer()
    -> Result<(), Box<dyn core::error::Error>> {
        let (host, mut editor) = Host::start_with_editor(RACK_3389, 122, OutputMode::Headless)?;
        let mut panel = Panel::new(&editor)?;
        let at = panel.selected;
        let pitch = panel.note(&editor, at).expect("first acid note").number;

        panel.key(KeyCode::KeyP, ModifiersState::empty(), &mut editor);
        panel.key(KeyCode::Enter, ModifiersState::empty(), &mut editor);
        assert!(!panel.key(KeyCode::ArrowUp, ModifiersState::empty(), &mut editor)); // First sound.
        panel.key(KeyCode::ArrowDown, ModifiersState::empty(), &mut editor);
        assert_eq!(panel.bass[0].preset, Some(FactoryPreset::Harmony));
        assert_eq!(panel.note(&editor, at).expect("acid note").number, pitch);
        assert_eq!(panel.preset_picker, PresetPicker::Selected(0));
        let focused_face = panel.face_state(&editor, 0);

        assert!(panel.key(KeyCode::Escape, ModifiersState::empty(), &mut editor));
        assert_eq!(panel.preset_picker, PresetPicker::Idle);
        assert!(panel.face_state(&editor, 0) != focused_face);
        panel.key(KeyCode::ArrowUp, ModifiersState::empty(), &mut editor);
        assert_eq!(
            panel.note(&editor, at).expect("transposed note").number,
            pitch + 1
        );
        assert_eq!(panel.bass[0].preset, Some(FactoryPreset::Harmony));

        panel.key(KeyCode::KeyP, ModifiersState::empty(), &mut editor);
        panel.key(KeyCode::Enter, ModifiersState::empty(), &mut editor);
        panel.key(KeyCode::Tab, ModifiersState::empty(), &mut editor);
        assert_eq!(panel.preset_picker, PresetPicker::Idle);
        assert_eq!(panel.selected.track, 1);
        panel.key(KeyCode::KeyP, ModifiersState::empty(), &mut editor);
        panel.key(KeyCode::Enter, ModifiersState::empty(), &mut editor);
        panel.key(KeyCode::Space, ModifiersState::empty(), &mut editor);
        assert_eq!(panel.preset_picker, PresetPicker::Selected(1));
        let fold = panel.artwork.fold_button(0);
        let (x, y) = panel
            .layout
            .face_fit(0)
            .to_surface((fold.x + 2.).into(), (fold.y + 2.).into());
        panel.press(x as f32, y as f32, false, &mut editor);
        assert!(panel.layout.collapsed(0));
        assert_eq!(panel.preset_picker, PresetPicker::Idle);
        host.shutdown()?;
        Ok(())
    }
}
