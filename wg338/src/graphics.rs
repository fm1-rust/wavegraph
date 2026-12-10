//! A Vello painter and the GPU-resident rack faceplate.

mod cache;
mod face;
mod scope;
mod scope_pass;

use cache::{Damage, RackFrame, RackImage};
use core::{convert::Infallible, error::Error, time::Duration};
use face::{Blit, CachedRack, Command, FaceVectors};
use std::collections::HashMap;
use std::sync::LazyLock;
use std::time::Instant;
use ttf_parser::{Face, OutlineBuilder};
use vello_gpu::{
    ClearSettings, Image, ImageSource, RenderOptions, RenderTarget, RenderTargetConfig, Renderer,
    Resources, Scene, TargetInit, TextureBindings, TextureId, TextureRegion,
    color::{AlphaColor, Srgb},
    kurbo::{Affine, BezPath, Circle, Line, Rect, Shape, Stroke},
    peniko::Gradient,
};
use wavegraph::{Editor, Playback, telemetry::SignalTap};
use wavegraph_ui::{NativePainter, Painter, PathElement, PathPainter, Point, Surface};

use crate::panel::{
    Bounds, Canvas, ChromeState, Control, ControlValues, Panel, RackLayout, RackView, WIDTH,
};
use wavegraph_ui::layout::PanelTransform;

/// Smallest full editor in desktop points per rack unit.
const MIN_EDITOR_SCALE: f64 = 0.70;

/// One transform for both HiDPI painting and pointer hit testing.
#[derive(Clone, Copy)]
pub(crate) struct Viewport {
    zoom: f64,
    pub(crate) view: RackView,
    pub(crate) width: f32,
    pub(crate) height: f32,
    density: f64,
    manually_folded: [bool; 4],
}

impl Viewport {
    #[allow(
        clippy::cast_possible_truncation,
        reason = "The rack allocator and hit targets use f32 logical units."
    )]
    fn new(width: u16, height: u16, density: f64, manually_folded: [bool; 4]) -> Self {
        let drawable = (f64::from(width), f64::from(height));
        // Fit the instruments, then give the entire window at that zoom to
        // the rack and master bus. The root origin is the drawable origin.
        let width_zoom = drawable.0 / f64::from(WIDTH);
        let zoom_for = |view: RackView| width_zoom.min(drawable.1 / f64::from(view.height()));
        let readable = MIN_EDITOR_SCALE * density;
        let view = if zoom_for(RackView::FULL) >= readable {
            RackView::FULL
        } else {
            // An editor can stay open only if both its width and its requested
            // height fit at the readable zoom. Trim fractional units so rounding
            // the budget cannot admit a page taller than the drawable.
            let budget = (drawable.0 >= f64::from(WIDTH) * readable)
                .then(|| (drawable.1 / readable).floor() as f32);
            RackView::compact_for(budget, manually_folded)
        };
        let zoom = zoom_for(view);
        Self {
            zoom,
            view,
            width: (drawable.0 / zoom) as f32,
            height: (drawable.1 / zoom) as f32,
            density,
            manually_folded,
        }
    }

    #[allow(
        clippy::cast_possible_truncation,
        reason = "Panel hit testing uses f32 logical coordinates."
    )]
    pub(crate) fn point(self, x: f64, y: f64) -> (f32, f32) {
        ((x / self.zoom) as f32, (y / self.zoom) as f32)
    }

    fn transform(self) -> Affine {
        Affine::scale(self.zoom)
    }
}

fn affine(mapping: PanelTransform) -> Affine {
    let scale = mapping.scale();
    let (x, y) = mapping.offset();
    Affine::new([scale, 0., 0., scale, x, y])
}

#[derive(Default)]
struct Outline(BezPath);

impl OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to((x, y));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to((x, y));
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.0.quad_to((x1, y1), (x, y));
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.0.curve_to((x1, y1), (x2, y2), (x, y));
    }
    fn close(&mut self) {
        self.0.close_path();
    }
}

struct Font {
    face: Face<'static>,
    outlines: HashMap<char, (BezPath, u16)>,
}

impl Font {
    fn new() -> Self {
        Self {
            face: Face::parse(epaint_default_fonts::UBUNTU_LIGHT, 0)
                .expect("bundled Ubuntu Light font"),
            outlines: HashMap::new(),
        }
    }

    fn glyph(&mut self, c: char) -> &(BezPath, u16) {
        self.outlines.entry(c).or_insert_with(|| {
            let id = self.face.glyph_index(c).unwrap_or_default();
            let mut outline = Outline::default();
            self.face.outline_glyph(id, &mut outline);
            (
                outline.0,
                self.face.glyph_hor_advance(id).unwrap_or_default(),
            )
        })
    }
}

struct ScenePainter<'a> {
    scene: &'a mut Scene,
    font: &'a mut Font,
    rack_transform: Affine,
    transform: Affine,
    layout: RackLayout,
    recording: Option<Vec<Command>>,
}

impl<'a> ScenePainter<'a> {
    fn new(
        scene: &'a mut Scene,
        font: &'a mut Font,
        layout: RackLayout,
        transform: Affine,
    ) -> Self {
        scene.set_transform(transform);
        Self {
            scene,
            font,
            rack_transform: transform,
            transform,
            layout,
            recording: None,
        }
    }

    fn color(&mut self, rgb: u32) {
        self.emit(Command::Color(rgb));
    }

    fn chrome(&mut self, panel: &Panel, editor: &Editor, scope: &scope::Trace) {
        panel.draw_chrome(self, editor);
        let master = self.layout.master_scope();
        self.text(master.x, master.y - 17., 10., "MASTER SCOPE", 0xABB4AE);
        scope.background(self);
    }
    fn fill_rounded(&mut self, b: Bounds, radius: f32) {
        let rect = Rect::new(
            b.x.into(),
            b.y.into(),
            (b.x + b.width).into(),
            (b.y + b.height).into(),
        );
        self.emit(Command::Fill(
            rect.to_rounded_rect(f64::from(radius)).to_path(0.1),
        ));
    }
}

fn srgb(rgb: u32) -> AlphaColor<Srgb> {
    let [_, r, g, b] = rgb.to_be_bytes();
    AlphaColor::from_rgb8(r, g, b)
}

impl Canvas for ScenePainter<'_> {
    #[allow(
        clippy::arithmetic_side_effects,
        reason = "Compose uniform affine transforms."
    )]
    fn set_face(&mut self, fit: Option<PanelTransform>) {
        self.transform = fit.map_or(self.rack_transform, |fit| self.rack_transform * affine(fit));
        self.scene.set_transform(self.transform);
    }

    #[allow(
        clippy::arithmetic_side_effects,
        reason = "Translate the title outlines into rack coordinates."
    )]
    fn rack_title(&mut self, x: f32, y: f32) {
        static OUTLINES: LazyLock<[BezPath; 2]> = LazyLock::new(|| {
            [
                wavegraph_ui::lettering::RACK_WORDMARK,
                include_str!("../assets/title/wg-338.path"),
            ]
            .map(|data| BezPath::from_svg(data).expect("bundled transport title outline"))
        });
        let origin = Affine::translate((f64::from(x), f64::from(y)));
        self.color(wavegraph_ui::palette::WORDMARK);
        for outline in OUTLINES.iter() {
            self.emit(Command::Fill(origin * outline));
        }
    }

    fn centered_text(&mut self, center_x: f32, y: f32, size: f32, text: &str, color: u32) {
        let advance: f32 = text
            .chars()
            .map(|ch| f32::from(self.font.glyph(ch).1))
            .sum();
        let width = advance * size / f32::from(self.font.face.units_per_em());
        self.text(center_x - width * 0.5, y, size, text, color);
    }

    fn rounded_rect(&mut self, b: Bounds, radius: f32, color: u32) {
        self.color(color);
        self.fill_rounded(b, radius);
    }

    fn rounded_gradient(&mut self, b: Bounds, radius: f32, colors: [u32; 3]) {
        let gradient =
            Gradient::new_linear((b.x, b.y), (b.x, b.y + b.height)).with_stops(colors.map(srgb));
        self.emit(Command::Gradient(gradient));
        self.fill_rounded(b, radius);
    }

    fn triangle(&mut self, a: (f32, f32), b: (f32, f32), c: (f32, f32), color: u32) {
        use PathElement::{Close, LineTo, MoveTo};
        let Ok(()) = self.fill_path(&[MoveTo(a), LineTo(b), LineTo(c), Close], color);
    }

    fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: u32) {
        self.color(color);
        self.emit(Command::Rect(Rect::new(
            x.into(),
            y.into(),
            (x + w).into(),
            (y + h).into(),
        )));
    }

    fn line(&mut self, x: f32, y: f32, x2: f32, y2: f32, width: f32, color: u32) {
        self.color(color);
        self.emit(Command::Stroke(
            Line::new((x, y), (x2, y2)).to_path(0.1),
            width.into(),
        ));
    }

    fn circle(&mut self, x: f32, y: f32, r: f32, color: u32) {
        self.color(color);
        self.emit(Command::Fill(Circle::new((x, y), r.into()).to_path(0.1)));
    }

    #[allow(
        clippy::arithmetic_side_effects,
        reason = "Composition of floating-point glyph transforms."
    )]
    fn text(&mut self, x: f32, y: f32, size: f32, text: &str, color: u32) {
        self.color(color);
        let scale = f64::from(size) / f64::from(self.font.face.units_per_em());
        let baseline = f64::from(y) + scale * f64::from(self.font.face.ascender());
        let mut pen = f64::from(x);
        for c in text.chars() {
            let (path, advance) = self.font.glyph(c);
            let local =
                Affine::translate((pen, baseline)) * Affine::scale_non_uniform(scale, -scale);
            if let Some(list) = &mut self.recording {
                list.push(Command::Glyph(c, local));
            } else {
                self.scene.set_transform(self.transform * local);
                self.scene.fill_path(path);
            }
            pen += scale * f64::from(*advance);
        }
        self.emit(Command::RestoreTransform);
    }
}

#[allow(
    clippy::cast_precision_loss,
    reason = "These coordinates lie within the logical panel."
)]
impl Painter for ScenePainter<'_> {
    type Color = u32;
    type Error = Infallible;

    fn fill_rect(&mut self, bounds: wavegraph_ui::Rect, color: u32) -> Result<(), Infallible> {
        self.rect(
            bounds.origin.x as f32,
            bounds.origin.y as f32,
            bounds.width as f32,
            bounds.height as f32,
            color,
        );
        Ok(())
    }

    fn fill_circle(&mut self, origin: Point, diameter: u16, color: u32) -> Result<(), Infallible> {
        let r = f32::from(diameter) * 0.5;
        self.circle(origin.x as f32 + r, origin.y as f32 + r, r, color);
        Ok(())
    }

    fn stroke_line(
        &mut self,
        a: Point,
        b: Point,
        width: u16,
        color: u32,
    ) -> Result<(), Infallible> {
        self.line(
            a.x as f32 + 0.5,
            a.y as f32 + 0.5,
            b.x as f32 + 0.5,
            b.y as f32 + 0.5,
            f32::from(width),
            color,
        );
        Ok(())
    }
}

fn native_path(path: &[PathElement]) -> BezPath {
    use vello_gpu::kurbo::PathEl;
    path.iter()
        .map(|element| match *element {
            PathElement::MoveTo(p) => PathEl::MoveTo(p.into()),
            PathElement::LineTo(p) => PathEl::LineTo(p.into()),
            PathElement::QuadTo(c, p) => PathEl::QuadTo(c.into(), p.into()),
            PathElement::CubicTo(c1, c2, p) => PathEl::CurveTo(c1.into(), c2.into(), p.into()),
            PathElement::Close => PathEl::ClosePath,
        })
        .collect()
}

impl PathPainter for ScenePainter<'_> {
    fn fill_path(&mut self, path: &[PathElement], color: u32) -> Result<(), Infallible> {
        self.color(color);
        self.emit(Command::Fill(native_path(path)));
        Ok(())
    }

    fn stroke_path(
        &mut self,
        path: &[PathElement],
        width: f32,
        color: u32,
    ) -> Result<(), Infallible> {
        if width.is_finite() && width > 0. {
            self.color(color);
            self.emit(Command::Stroke(native_path(path), width.into()));
        }
        Ok(())
    }
}

impl NativePainter for ScenePainter<'_> {
    type Target = Self;
    fn target_mut(&mut self) -> &mut Self {
        self
    }
}

impl Surface for ScenePainter<'_> {
    type Color = u32;
    type Error = Infallible;

    #[allow(
        clippy::arithmetic_side_effects,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "The invertible face transform maps rack bounds to finite drawing coordinates."
    )]
    fn bounds(&self) -> wavegraph_ui::Rect {
        let window = self.layout.window_bounds();
        let rack = Rect::new(0., 0., window.width.into(), window.height.into());
        let bounds = if self.transform == self.rack_transform {
            rack
        } else {
            (self.transform.inverse() * self.rack_transform).transform_rect_bbox(rack)
        }
        .expand();
        wavegraph_ui::Rect {
            origin: Point::new(bounds.x0 as i32, bounds.y0 as i32),
            width: bounds.width() as u32,
            height: bounds.height() as u32,
        }
    }

    fn clear(&mut self, color: u32) -> Result<(), Infallible> {
        self.fill_rect(self.bounds(), color)
    }
}

pub(crate) struct RackRenderer {
    renderer: Renderer,
    resources: Resources,
    scene: Scene,
    backdrop: RackImage,
    controls: RackImage,
    preset_menu: Option<(Option<crate::panel::PresetMenu>, RackImage)>,
    values: Option<ControlValues>,
    chrome_state: ChromeState,
    damage: Damage,
    content_changed: bool,
    viewport: Viewport,
    font: Font,
    faces: [FaceVectors; 4],
    scope: scope::Trace,
    channels: [scope::Trace; 4],
    scope_pass: scope_pass::ScopePass,
    monitor: scope::Monitor,
    format: wgpu::TextureFormat,
    cached: Option<CachedRack>,
    pub(crate) refine_at: Option<Instant>,
}

const FACEPLATE: TextureId = TextureId(1);

impl RackRenderer {
    pub(crate) fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        width: u16,
        height: u16,
        density: f64,
    ) -> Self {
        let (renderer, resources) = Renderer::new(
            device,
            queue,
            &RenderTargetConfig {
                format,
                width,
                height,
            },
        );
        // The first faceplate draw positions each visible scope from the panel layout.
        let unpositioned = Bounds::new(0., 0., 0., 0.);
        Self {
            renderer,
            resources,
            scene: Scene::new(width, height),
            backdrop: RackImage::new(device, format, width, height),
            controls: RackImage::new(device, format, 1, 1),
            preset_menu: None,
            values: None,
            chrome_state: ChromeState::default(),
            damage: Damage::default(),
            content_changed: true,
            viewport: Viewport::new(width, height, density, [false; 4]),
            font: Font::new(),
            faces: Default::default(),
            scope: scope::Trace::new(scope::Screen::master(unpositioned)),
            channels: core::array::from_fn(|t| {
                scope::Trace::new(scope::Screen::channel(t, unpositioned))
            }),
            scope_pass: scope_pass::ScopePass::new(device, format),
            monitor: scope::Monitor::Idle,
            format,
            cached: None,
            refine_at: None,
        }
    }

    pub(crate) fn viewport(&self) -> Viewport {
        self.viewport
    }

    pub(crate) fn matches_drawable(&self, width: u32, height: u32, density: f64) -> bool {
        u32::from(self.scene.width()) == width
            && u32::from(self.scene.height()) == height
            && self.viewport.density == density
    }

    pub(crate) fn resize(
        &mut self,
        width: u16,
        height: u16,
        density: f64,
        manually_folded: [bool; 4],
    ) -> bool {
        let drawable_changed = !self.matches_drawable(u32::from(width), u32::from(height), density);
        if !drawable_changed
            && (!self.viewport.view.is_compact()
                || self.viewport.manually_folded == manually_folded)
        {
            return false;
        }
        if self.scene.width() != width || self.scene.height() != height {
            self.scene.reset_and_resize(width, height);
        }
        let viewport = Viewport::new(width, height, density, manually_folded);
        let changed = drawable_changed || self.viewport.view != viewport.view;
        self.viewport = viewport;
        if changed {
            self.invalidate_geometry();
        }
        changed
    }

    pub(crate) fn needs_redraw(&self) -> bool {
        self.monitor.active()
    }

    pub(crate) fn invalidate(&mut self) {
        self.content_changed = true;
    }

    pub(crate) fn invalidate_geometry(&mut self) {
        // One native-resolution redraw after the last geometry change, even
        // when the transport is stopped and the window would otherwise sleep.
        self.refine_at = Instant::now().checked_add(Duration::from_millis(120));
    }

    /// During a responsive resize the scene contains the reflowed rack.
    /// Otherwise the backdrop texture holds the complete static artwork.
    fn draw_static(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        panel: &Panel,
        editor: &Editor,
    ) -> Result<RackFrame, Box<dyn Error>> {
        let layout = panel.layout();
        let zoom = self.viewport.zoom;
        let master = layout.master_scope();
        self.scope.position(scope::Screen::master(master));
        self.scene.reset();
        let cached = self.cached;
        let reuse = cached
            .as_ref()
            .and_then(|cache| cache.reuse(&layout, zoom, self.refine_at.is_some()));
        let preview_edit = self.content_changed && self.refine_at.is_some() && reuse.is_some();
        let source = match reuse {
            Some(Blit::Rack(scale)) if !self.content_changed => {
                return Ok(RackFrame::Cached(scale));
            }
            Some(Blit::Faces(source)) if !self.content_changed => Some(source),
            _ => None,
        };
        let changed: [bool; 4] = core::array::from_fn(|t| {
            self.content_changed && self.faces[t].update(panel.face_state(editor, t))
        });
        let native = cached
            .as_ref()
            .filter(|cache| cache.exact && cache.layout == layout && cache.zoom == zoom);
        if self.content_changed && native.is_some() && self.chrome_state == panel.chrome_state() {
            self.damage = Damage {
                faces: changed,
                footer: panel.step_editor_open(),
            };
            self.refresh_regions(device, queue, panel, editor)?;
            self.content_changed = false;
            return Ok(RackFrame::Cached(1.));
        }
        let transform = self.viewport.transform();
        let mut painter = ScenePainter::new(&mut self.scene, &mut self.font, layout, transform);
        painter.chrome(panel, editor, &self.scope);
        let art = panel.artwork();
        let reusable = if preview_edit {
            cached.as_ref()
        } else {
            native
        };
        let mut exact = true;
        let mut sampled_backdrop = false;
        for (t, trace) in self.channels.iter_mut().enumerate() {
            painter.set_face(Some(layout.face_fit(t)));
            if layout.collapsed(t) {
                trace.clear();
            } else {
                trace.position(scope::Screen::channel(t, art.channel_scope(t)));
            }
            if let Some(source) = source.or(reusable.filter(|_| !changed[t])) {
                source.blit_face(painter.scene, t, painter.transform);
                sampled_backdrop = true;
                exact &= native.is_some();
            } else {
                self.faces[t].paint(
                    &mut painter,
                    panel,
                    editor,
                    t,
                    self.viewport.view.is_compact(),
                    trace,
                );
            }
        }
        if source.is_some() {
            return Ok(RackFrame::Reflowed);
        }
        // Sample unaffected faces from the previous backdrop. Write to the
        // other texture so the source is never also the render attachment.
        self.replace_backdrop(device, queue, sampled_backdrop)?;
        self.cached = Some(CachedRack {
            layout,
            zoom,
            exact,
        });
        self.content_changed = false;
        self.chrome_state = panel.chrome_state();
        self.damage = Damage::default();
        self.values = None;
        self.scene.reset();
        Ok(RackFrame::Rebuilt)
    }

    #[allow(
        clippy::arithmetic_side_effects,
        reason = "The transform combines rack zoom with the fitted instrument face."
    )]
    pub(crate) fn draw(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        target: &wgpu::TextureView,
        panel: &Panel,
        editor: &Editor,
        playback: Playback,
    ) -> Result<(), Box<dyn Error>> {
        let transform = self.viewport.transform();
        let layout = panel.layout();
        let fits: [_; 4] = core::array::from_fn(|track| layout.face_fit(track));
        let frame = self.draw_static(device, queue, panel, editor)?;
        let channel_scales = fits.map(|fit| self.viewport.zoom * fit.scale());
        let playback = self.update_scopes(editor, playback, panel, channel_scales);
        let values = panel.control_values(editor, &playback);
        let retained = self.draw_controls(device, queue, panel, values, frame)?;
        let mut painter = ScenePainter::new(&mut self.scene, &mut self.font, layout, transform);
        panel.draw_playback(&mut painter, editor, &playback);
        let mut encoder = device.create_command_encoder(&Default::default());
        render(
            &mut self.renderer,
            &mut self.resources,
            &self.scene,
            &mut encoder,
            target,
            if retained {
                &self.controls.bindings
            } else {
                &self.backdrop.bindings
            },
            clear_target(),
        )?;
        let mut scopes = [scope_pass::ScopeParams::default(); 5];
        scopes[0] = self.scope.prepare(&self.scope_pass, queue, 0, transform);
        for (track, trace) in self.channels.iter_mut().enumerate() {
            if !layout.collapsed(track) {
                let slot = track + 1;
                scopes[slot] = trace.prepare(
                    &self.scope_pass,
                    queue,
                    slot,
                    transform * affine(fits[track]),
                );
            }
        }
        self.scope_pass.draw(
            queue,
            &mut encoder,
            target,
            [self.scene.width(), self.scene.height()],
            scopes,
        );
        if let Some(menu) = panel.preset_picker.menu() {
            self.draw_preset_menu(device, &mut encoder, target, panel, menu)?;
        }
        queue.submit([encoder.finish()]);
        Ok(())
    }

    fn update_scopes(
        &mut self,
        editor: &Editor,
        playback: Playback,
        panel: &Panel,
        channel_scales: [f64; 4],
    ) -> Playback {
        let layout = panel.layout();
        let scale = self.viewport.zoom;
        let above_floor = above_meter_floor(&playback);
        if playback.step.is_some() || (!self.monitor.active() && above_floor) {
            self.monitor = scope::Monitor::Playing;
        }
        let mut idle = Playback::default();
        idle.paused_step = playback.paused_step;
        if !self.monitor.active() {
            return idle;
        }
        let mut fresh = editor
            .waveform_at(SignalTap::Main)
            .is_some_and(|w| self.scope.update(&w, scale));
        let mixer = editor.control().graph().node("mixer").map(|n| n.id);
        for (input, trace) in self.channels.iter_mut().enumerate() {
            if !layout.collapsed(input)
                && let Some(node) = mixer
                && let Some(waveform) = editor.waveform_at(SignalTap::Inlet {
                    node,
                    port: u8::try_from(input).expect("four rack channels"),
                })
            {
                fresh |= trace.update(&waveform, channel_scales[input]);
            }
        }
        if playback.step.is_none() {
            let signal = above_floor
                || self.scope.visible_signal(scale)
                || self
                    .channels
                    .iter()
                    .zip(channel_scales)
                    .any(|(trace, scale)| trace.visible_signal(scale));
            self.monitor.stopped(
                Instant::now(),
                fresh,
                signal,
                panel.echo_interval(editor.tempo()),
            );
            if !self.monitor.active() {
                self.scope.clear();
                self.channels.iter_mut().for_each(scope::Trace::clear);
                return idle;
            }
        }
        playback
    }
}

fn blit(scene: &mut Scene, transform: Affine, pixels: Rect) {
    scene.set_transform(transform);
    scene.set_paint(Image {
        image: ImageSource::external_texture(FACEPLATE, TextureRegion::Full, false),
        sampler: Default::default(),
    });
    scene.fill_rect(&pixels);
}

/// The rack meters cover the top 48 dB.
pub(crate) fn above_meter_floor(playback: &Playback) -> bool {
    playback
        .measurements
        .peaks()
        .any(|(_, peak)| peak.maximum() > 0.00398)
}

fn cache_view(
    device: &wgpu::Device,
    format: wgpu::TextureFormat,
    width: u16,
    height: u16,
) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("WG-338 faceplate"),
            size: wgpu::Extent3d {
                width: width.into(),
                height: height.into(),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        })
        .create_view(&Default::default())
}

fn render(
    renderer: &mut Renderer,
    resources: &mut Resources,
    scene: &Scene,
    encoder: &mut wgpu::CommandEncoder,
    target: &wgpu::TextureView,
    bindings: &TextureBindings,
    target_init: TargetInit<'_>,
) -> Result<(), Box<dyn Error>> {
    let mut options = RenderOptions::default();
    options.target_init = target_init;
    renderer.render(
        scene,
        resources,
        encoder,
        RenderTarget {
            view: target,
            depth_view: None,
        },
        bindings,
        options,
    )?;
    Ok(())
}

fn clear_target() -> TargetInit<'static> {
    TargetInit::Clear(ClearSettings::Viewport {
        color: srgb(0x141616),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panel::{COMPACT_HEIGHT, FULL_RACK_HEIGHT};
    use vello_gpu::kurbo::Point;
    use wavegraph::{Host, OutputMode, RACK_3389};

    fn headless_rack() -> Result<(Host, Editor, Panel), Box<dyn Error>> {
        let (host, editor) = Host::start_with_pattern_banks(
            RACK_3389,
            122,
            OutputMode::Headless,
            crate::patterns::banks(),
        )?;
        let panel = Panel::new(&editor)?;
        Ok((host, editor, panel))
    }

    #[test]
    fn resizing_reuses_pixels_until_the_presentation_changes_or_the_drag_settles()
    -> Result<(), Box<dyn Error>> {
        let (host, _editor, mut panel) = headless_rack()?;
        let cache = CachedRack {
            layout: panel.layout(),
            zoom: 1.,
            exact: true,
        };
        let mut resize = |width, height, density| {
            let vp = Viewport::new(width, height, density, panel.manual_folds());
            panel.set_window(vp.view, vp.width, vp.height);
            (panel.layout(), vp.zoom)
        };
        let (retina, zoom) = resize(2528, 1612, 2.);
        assert!(matches!(
            cache.reuse(&retina, zoom, true),
            Some(Blit::Rack(2.))
        ));
        assert!(cache.reuse(&retina, zoom, false).is_none());
        let preview = CachedRack {
            exact: false,
            zoom,
            layout: retina,
        };
        assert!(matches!(
            preview.reuse(&retina, zoom, true),
            Some(Blit::Rack(1.))
        ));
        assert!(preview.reuse(&retina, zoom, false).is_none());

        let (wide, zoom) = resize(2000, 806, 1.);
        assert!(matches!(
            cache.reuse(&wide, zoom, true),
            Some(Blit::Faces(_))
        ));
        assert!(cache.reuse(&wide, zoom, false).is_none());

        let (strips, zoom) = resize(800, 600, 1.);
        assert!(cache.reuse(&strips, zoom, true).is_none());
        let (original, zoom) = resize(1264, 806, 1.);
        assert!(matches!(
            cache.reuse(&original, zoom, false),
            Some(Blit::Rack(1.))
        ));
        host.shutdown()?;
        Ok(())
    }

    #[test]
    fn the_root_layout_owns_the_entire_drawable_on_both_sides_of_the_fold_breakpoint()
    -> Result<(), Box<dyn Error>> {
        let (host, _editor, mut panel) = headless_rack()?;
        for (w, h, density, design_height) in [
            (1264, 806, 1., FULL_RACK_HEIGHT),
            (1265, 806, 1., FULL_RACK_HEIGHT),
            (1264, 807, 1., FULL_RACK_HEIGHT),
            (2000, 806, 1., FULL_RACK_HEIGHT),
            (4000, 1612, 2., FULL_RACK_HEIGHT),
            (1264, 1200, 1., FULL_RACK_HEIGHT),
            (885, 566, 1., FULL_RACK_HEIGHT),
            (884, 566, 1., COMPACT_HEIGHT),
            (800, 900, 1., COMPACT_HEIGHT),
            (1600, 1800, 2., COMPACT_HEIGHT),
            (1800, 500, 1., COMPACT_HEIGHT),
        ] {
            let viewport = Viewport::new(w, h, density, panel.manual_folds());
            assert_eq!(viewport.view.height(), design_height);
            panel.set_window(viewport.view, viewport.width, viewport.height);
            let bounds = panel.layout().window_bounds();
            assert_eq!((bounds.x, bounds.y), (0., 0.));
            let end = viewport.transform() * Point::new(bounds.width.into(), bounds.height.into());
            assert!((end.x - f64::from(w)).abs() < 0.001);
            assert!((end.y - f64::from(h)).abs() < 0.001);
            for px in [0.5, f64::from(w) / 2., f64::from(w) - 0.5] {
                for py in [0.5, f64::from(h) / 2., f64::from(h) - 0.5] {
                    let (x, y) = viewport.point(px, py);
                    assert!(panel.shell_contains(x, y));
                }
            }
            assert!(!panel.shell_contains(bounds.width, 10.));
            assert!(!panel.shell_contains(10., bounds.height));
        }
        host.shutdown()?;
        Ok(())
    }

    #[test]
    fn resizing_at_the_stock_aspect_ratio_scales_every_control_and_its_hit_target() {
        // These physical sizes also represent the same window at 1×, 1.5×
        // and 2× display densities. It has the same rack layout at each one.
        for (w, h, density, scale) in [
            (1896, 1209, 2., 1.5),
            (1264, 806, 1., 1.),
            (1896, 1209, 1.5, 1.5),
            (2528, 1612, 2., 2.),
        ] {
            let viewport = Viewport::new(w, h, density, [false; 4]);
            assert!(!viewport.view.is_compact());
            assert_eq!(viewport.point(0., 0.), (0., 0.));
            let point = Point::new(730., 515.);
            let surface = viewport.transform() * point;
            assert_eq!((surface.x, surface.y), (730. * scale, 515. * scale));
            assert_eq!(viewport.point(surface.x, surface.y), (730., 515.));
        }
    }

    #[test]
    fn a_dragged_divider_keeps_its_hit_target_across_aspect_and_density_changes()
    -> Result<(), Box<dyn Error>> {
        let (host, mut editor, mut panel) = headless_rack()?;
        let x = 300.;
        let y = (0_u16..)
            .map(f32::from)
            .take_while(|&y| y < FULL_RACK_HEIGHT)
            .find(|&y| panel.resize_cursor(x, y))
            .expect("upper divider")
            + 2.;
        let pointer = |viewport: Viewport, y: f64| {
            let screen = viewport.transform() * Point::new(f64::from(x), y);
            viewport.point(screen.x.round(), screen.y.round())
        };
        let wide = Viewport::new(1800, 900, 1., panel.manual_folds());
        panel.set_window(wide.view, wide.width, wide.height);
        let (px, py) = pointer(wide, y.into());
        assert!(panel.resize_cursor(px, py));
        panel.press(px, py, false, &mut editor);
        let (px, py) = pointer(wide, f64::from(y) - 12.);
        assert!(panel.drag(px, py, false, &mut editor));
        panel.release();

        let adjusted = panel.layout();
        let fit = adjusted.face_fit(0);
        assert!(fit.scale() < 1.);
        let mut scene = Scene::new(1800, 900);
        let mut font = Font::new();
        let mut painter = ScenePainter {
            scene: &mut scene,
            font: &mut font,
            rack_transform: wide.transform(),
            transform: wide.transform(),
            layout: adjusted,
            recording: None,
        };
        painter.set_face(Some(fit));
        let scope = adjusted.authored().channel_scope(0);
        let center = Point::new(
            (scope.x + scope.width * 0.5).into(),
            (scope.y + scope.height * 0.5).into(),
        );
        let screen = painter.transform * center;
        let (rack_x, rack_y) = wide.point(screen.x, screen.y);
        let (track, (art_x, art_y)) = adjusted.face_at(rack_x, rack_y).expect("visible scope");
        assert_eq!(track, 0);
        assert!(
            (f64::from(art_x) - center.x).abs() < 0.001
                && (f64::from(art_y) - center.y).abs() < 0.001
        );
        painter.set_face(None);
        assert_eq!(painter.transform, wide.transform());

        let tall = Viewport::new(2300, 2100, 2., panel.manual_folds());
        panel.set_window(tall.view, tall.width, tall.height);
        for i in 0..4 {
            assert_eq!(
                panel.layout().face_fit(i).scale(),
                adjusted.face_fit(i).scale()
            );
        }
        // The master section can move the whole row. Use the actual edge of
        // its visible face to pick up the same divider in the new window.
        let artwork = panel.layout().authored();
        let face_bottom = artwork.channel_scope(0);
        let reference_y = f64::from(face_bottom.y + face_bottom.height);
        let wide_ref = adjusted.face_fit(0).to_surface(0., reference_y).1;
        let tall_ref = panel.layout().face_fit(0).to_surface(0., reference_y).1;
        let (px, py) = pointer(tall, f64::from(y) - 12. + (tall_ref - wide_ref));
        assert!(panel.resize_cursor(px, py));
        host.shutdown()?;
        Ok(())
    }

    #[test]
    fn compact_breakpoint_uses_desktop_points_on_both_axes() {
        for (w, h, compact) in [(885, 565, false), (884, 565, true), (885, 564, true)] {
            let desktop = Viewport::new(w, h, 1., [false; 4]);
            let retina = Viewport::new(w * 2, h * 2, 2., [false; 4]);
            assert_eq!(desktop.view.is_compact(), compact);
            assert_eq!(retina.view.is_compact(), compact);
            assert_eq!(retina.zoom, desktop.zoom * 2.);
            assert_eq!(retina.point(600., 400.), desktop.point(300., 200.));
        }
    }
}
