//! Static instrument vectors stay in the artwork's own coordinate system.

use super::{Affine, BezPath, Gradient, Rect, ScenePainter, Stroke, srgb};

pub(super) enum Command {
    Color(u32),
    Gradient(Gradient),
    Rect(Rect),
    Fill(BezPath),
    Stroke(BezPath, f64),
    Glyph(char, Affine),
    RestoreTransform,
}

impl Command {
    #[allow(
        clippy::arithmetic_side_effects,
        reason = "Compose glyph and face transforms."
    )]
    fn replay(&self, painter: &mut ScenePainter<'_>) {
        let scene = &mut painter.scene;
        match self {
            Self::Color(rgb) => scene.set_paint(srgb(*rgb)),
            Self::Gradient(gradient) => scene.set_paint(gradient.clone()),
            Self::Rect(rect) => scene.fill_rect(rect),
            Self::Fill(path) => scene.fill_path(path),
            Self::Stroke(path, width) => {
                scene.set_stroke(Stroke::new(*width));
                scene.stroke_path(path);
            }
            Self::Glyph(ch, local) => {
                scene.set_transform(painter.transform * *local);
                scene.fill_path(&painter.font.glyph(*ch).0);
            }
            Self::RestoreTransform => scene.set_transform(painter.transform),
        }
    }
}

impl ScenePainter<'_> {
    pub(super) fn emit(&mut self, command: Command) {
        if let Some(list) = &mut self.recording {
            list.push(command);
        } else {
            command.replay(self);
        }
    }
}

#[derive(Default)]
pub(super) struct FaceVectors {
    // Fold controls differ between an explicitly folded and an automatic strip.
    presentation: Option<(bool, bool)>,
    commands: Vec<Command>,
}

impl FaceVectors {
    pub(super) fn invalidate(&mut self) {
        self.presentation = None;
    }

    pub(super) fn draw(
        &mut self,
        painter: &mut ScenePainter<'_>,
        folded: bool,
        compact: bool,
        draw: impl FnOnce(&mut ScenePainter<'_>),
    ) {
        let presentation = (folded, folded && compact);
        if self.presentation != Some(presentation) {
            self.commands.clear();
            painter.recording = Some(core::mem::take(&mut self.commands));
            draw(painter);
            self.commands = painter.recording.take().expect("active face recording");
            self.presentation = Some(presentation);
        }
        for command in &self.commands {
            command.replay(painter);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graphics::{Canvas, Font, RackLayout, Scene};
    use wavegraph_ui::layout::PanelTransform;

    #[test]
    fn changing_a_face_transform_replays_its_vectors_without_rebuilding_the_artwork() {
        let mut scene = Scene::new(800, 600);
        let mut font = Font::new();
        let mut painter = ScenePainter {
            scene: &mut scene,
            font: &mut font,
            rack_transform: Affine::IDENTITY,
            transform: Affine::IDENTITY,
            layout: RackLayout::new(1264., 806.),
            recording: None,
        };
        let mut face = FaceVectors::default();
        let mut builds = 0;
        for (zoom, folded, compact, edit, expected) in [
            (1., false, false, false, 1),
            (0.75, false, false, false, 1),
            (0.75, true, false, false, 2),
            (1., true, false, false, 2),
            (1., true, true, false, 3),
            (1., true, true, true, 4),
        ] {
            painter.set_face(PanelTransform::new(zoom, 20., 10.));
            if edit {
                face.invalidate();
            }
            face.draw(&mut painter, folded, compact, |p| {
                builds += 1;
                p.circle(40., 60., 6., 0xffffff);
                p.text(20., 30., 12., "LEVEL", 0x111111);
            });
            assert_eq!(builds, expected);
        }
    }
}
