//! Direct factory program keys on each bass-line faceplate.
use super::{Bounds, Canvas, Editor, Panel, RackLayout};
use wavegraph_303::FactoryPreset;
use wavegraph_core::Preset;
use wavegraph_ui::palette::rack;

impl RackLayout {
    pub(super) fn preset_key(&self, t: usize, index: usize) -> Bounds {
        Bounds::new(
            35. + index as f32 * 15.5,
            self.top(t) + if self.collapsed(t) { 40. } else { 38. },
            14.5,
            15.,
        )
    }
}

impl Panel {
    pub(super) fn draw_presets(&self, c: &mut impl Canvas, t: usize) {
        let first = self.artwork.preset_key(t, 0);
        let current = self.bass[t].preset;
        c.text(
            first.x,
            first.y - 13.,
            10.,
            current.as_ref().map_or("PRESETS", Preset::name),
            super::INSTRUMENT_COLORS[t].ink,
        );
        for (i, preset) in FactoryPreset::ALL.into_iter().enumerate() {
            let b = self.artwork.preset_key(t, i);
            let active = Some(preset) == current;
            c.rect(
                b.x,
                b.y,
                b.width,
                b.height,
                if active { 0xad3d32 } else { rack::BACK },
            );
            c.centered_text(
                b.x + b.width * 0.5,
                b.y + 1.,
                10.,
                &(i + 1).to_string(),
                rack::TEXT,
            );
        }
    }

    pub(super) fn cycle_preset(&mut self, t: usize, back: bool, editor: &Editor) {
        let n = FactoryPreset::ALL.len();
        let next = self.bass[t]
            .preset
            .and_then(|p| FactoryPreset::ALL.iter().position(|&s| s == p))
            .map_or(if back { n - 1 } else { 0 }, |i| {
                (i + if back { n - 1 } else { 1 }) % n
            });
        self.recall_preset(t, FactoryPreset::ALL[next], editor);
    }

    pub(super) fn recall_preset(&mut self, t: usize, preset: FactoryPreset, editor: &Editor) {
        if let Err(err) = self
            .devices
            .load_bass_preset(t, preset, editor, self.layout)
        {
            self.error = Some(err.to_string());
            return;
        }
        self.bass[t].preset = Some(preset);
        self.error = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wavegraph::{ClipEvent, Host, MidiCommand, MidiMessage, OutputMode, RACK_3389};
    use wavegraph_303::{Message, Parameter, Program, Waveform};
    use wavegraph_core::parameter::ParameterOwner;
    use winit::keyboard::{KeyCode, ModifiersState};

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
    fn direct_keys_target_their_own_voice_after_resize() -> Result<(), Box<dyn core::error::Error>>
    {
        let (host, mut editor) = Host::start_with_editor(RACK_3389, 122, OutputMode::Headless)?;
        let mut panel = Panel::new(&editor)?;
        panel.set_shell_size(1840., 1290.);
        let patterns = editor.patterns().to_vec();
        let i = FactoryPreset::ALL
            .iter()
            .position(|&p| p == FactoryPreset::DevilDrive)
            .expect("factory preset");
        let b = panel.artwork.preset_key(1, i);
        let (x, y) = panel
            .layout
            .face_fit(1)
            .to_surface((b.x + 2.).into(), (b.y + 2.).into());
        assert!(panel.press(x as f32, y as f32, false, &mut editor));
        panel.wait_for_controls(&editor, |p| p.tracks[1].muffler == 2);
        assert_eq!(panel.bass[1].preset, Some(FactoryPreset::DevilDrive));
        assert_eq!(panel.bass[0].preset, None);
        panel.key(KeyCode::KeyP, ModifiersState::empty(), &mut editor);
        assert_eq!(
            panel.bass[1].preset,
            Some(FactoryPreset::ALL[(i + 1) % FactoryPreset::ALL.len()])
        );
        assert_eq!(panel.bass[0].preset, None);
        assert_eq!(editor.patterns(), patterns);
        host.shutdown()?;
        Ok(())
    }
}
