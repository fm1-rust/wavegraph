//! Reuse static instrument artwork across rack transforms.

use super::{
    Affine, BezPath, Gradient, RackLayout, Rect, Scene, ScenePainter, Stroke, affine, blit,
    vello_color,
};
use super::{Editor, Panel, scope::Trace};
use crate::panel::{Area, Bounds, FaceState};

/// Geometry of the last rack drawn into the static texture. Live overlays
/// are never part of this image.
#[derive(Clone, Copy)]
pub(super) struct CachedRack {
    pub(super) layout: RackLayout,
    pub(super) zoom: f64,
    /// A bank can change while a drag is sampling other faces at a new scale.
    /// Those pixels remain suitable for preview until the native redraw.
    pub(super) exact: bool,
}

pub(super) enum Blit<'a> {
    Rack(f64),
    Faces(&'a CachedRack),
}

impl CachedRack {
    #[allow(
        clippy::arithmetic_side_effects,
        reason = "Map the previous device rectangle to its new position."
    )]
    pub(super) fn blit_area(
        &self,
        scene: &mut Scene,
        area: Area,
        dest: Bounds,
        transform: Affine,
    ) -> bool {
        let old = area.bounds(self.layout);
        if (dest.width, dest.height) != (old.width, old.height) {
            return false;
        }
        let rect = Rect::from_origin_size(
            (old.x, old.y),
            (f64::from(old.width), f64::from(old.height)),
        );
        let source = Affine::scale(self.zoom);
        let translate = Affine::translate((f64::from(dest.x - old.x), f64::from(dest.y - old.y)));
        blit(
            scene,
            transform * translate * source.inverse(),
            source.transform_rect_bbox(rect),
        );
        true
    }

    pub(super) fn reuse(&self, layout: &RackLayout, zoom: f64, resizing: bool) -> Option<Blit<'_>> {
        if !resizing && !self.exact {
            None
        } else if self.layout == *layout && (self.zoom == zoom || resizing) {
            Some(Blit::Rack(zoom / self.zoom))
        } else if resizing && self.layout.same_faceplates(layout) {
            Some(Blit::Faces(self))
        } else {
            None
        }
    }

    #[allow(
        clippy::arithmetic_side_effects,
        reason = "Both affines map the same authored face into physical pixels."
    )]
    pub(super) fn blit_face(&self, scene: &mut Scene, track: usize, to_screen: Affine) {
        let to_texture = Affine::scale(self.zoom) * affine(self.layout.face_fit(track));
        let b = self.layout.authored_face_bounds(track);
        let face = Rect::from_origin_size((b.x, b.y), (f64::from(b.width), f64::from(b.height)));
        // Include the full texels that already contain the antialiased edges.
        let texels = to_texture.transform_rect_bbox(face).expand();
        blit(scene, to_screen * to_texture.inverse(), texels);
    }
}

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
            Self::Color(rgb) => scene.set_paint(vello_color(*rgb)),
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
    presentation: Option<bool>,
    commands: Vec<Command>,
    state: Option<FaceState>,
}

impl FaceVectors {
    pub(super) fn paint(
        &mut self,
        painter: &mut ScenePainter<'_>,
        panel: &Panel,
        editor: &Editor,
        track: usize,
        trace: &Trace,
    ) {
        let folded = panel.layout().collapsed(track);
        self.draw(painter, folded, |p| panel.draw_face(p, editor, track));
        if !folded {
            trace.background(painter);
        }
    }

    pub(super) fn update(&mut self, state: FaceState) -> bool {
        if self.state.as_ref() == Some(&state) {
            return false;
        }
        self.state = Some(state);
        self.invalidate();
        true
    }

    pub(super) fn invalidate(&mut self) {
        self.presentation = None;
    }

    pub(super) fn draw(
        &mut self,
        painter: &mut ScenePainter<'_>,
        folded: bool,
        draw: impl FnOnce(&mut ScenePainter<'_>),
    ) {
        let presentation = folded;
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
    use crate::graphics::{Canvas, Font};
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
        for (zoom, folded, edit, expected) in [
            (1., false, false, 1),
            (0.75, false, false, 1),
            (0.75, true, false, 2),
            (1., true, false, 2),
            (1., true, true, 3),
        ] {
            painter.set_face(PanelTransform::new(zoom, 20., 10.));
            if edit {
                face.invalidate();
            }
            face.draw(&mut painter, folded, |p| {
                builds += 1;
                p.circle(40., 60., 6., 0xffffff);
                p.text(20., 30., 12., "LEVEL", 0x111111);
            });
            assert_eq!(builds, expected);
        }
    }
}
