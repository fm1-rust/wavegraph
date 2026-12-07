//! A Vello painter and the GPU-resident rack faceplate.

mod scope;

use core::{convert::Infallible, error::Error};
use std::collections::HashMap;
use std::time::Instant;
use ttf_parser::{Face, OutlineBuilder};
use vello_gpu::{
    Image, ImageSource, RenderOptions, RenderTarget, RenderTargetConfig, Renderer, Resources,
    Scene, TextureBindings, TextureId, TextureRegion,
    color::{AlphaColor, Srgb},
    kurbo::{Affine, BezPath, Circle, Line, Rect, Shape, Stroke},
    peniko::Gradient,
};
use wavegraph::{Editor, Playback};
use wavegraph_ui::{NativePainter, Painter, PathElement, PathPainter, Point, Surface};

use crate::panel::{Bounds, Canvas, MIN_HEIGHT, Panel, RackLayout, WIDTH};
use wavegraph_ui::layout::PanelTransform;

/// One transform for both HiDPI painting and pointer hit testing.
#[derive(Clone, Copy)]
pub(crate) struct Viewport {
    mapping: PanelTransform,
    density: f64,
    pub(crate) logical_size: (f32, f32),
}

impl Viewport {
    #[allow(
        clippy::cast_possible_truncation,
        reason = "GPU surface dimensions are bounded and rack controls use f32 coordinates."
    )]
    pub(crate) fn new(width: u16, height: u16, density: f64) -> Self {
        let width = f64::from(width);
        let height = f64::from(height);
        // Keep controls at the desktop's logical size whenever the full rack fits.
        // Scale the compact rack only after it reaches its minimum dimensions.
        let scale = density
            .min(width / f64::from(WIDTH))
            .min(height / f64::from(MIN_HEIGHT));
        Self {
            mapping: PanelTransform::new(scale, 0., 0.)
                .expect("nonempty drawable and positive density"),
            density,
            logical_size: ((width / scale) as f32, (height / scale) as f32),
        }
    }

    #[allow(
        clippy::cast_possible_truncation,
        reason = "Panel hit testing uses f32 logical coordinates."
    )]
    pub(crate) fn point(self, x: f64, y: f64) -> (f32, f32) {
        let (x, y) = self.mapping.to_panel(x, y);
        (x as f32, y as f32)
    }

    fn transform(self) -> Affine {
        let scale = self.mapping.scale();
        let (x, y) = self.mapping.offset();
        Affine::new([scale, 0., 0., scale, x, y])
    }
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
    transform: Affine,
    layout: RackLayout,
}

impl ScenePainter<'_> {
    fn color(&mut self, rgb: u32) {
        self.scene.set_paint(srgb(rgb));
    }
    fn fill_rounded(&mut self, b: Bounds, radius: f32) {
        let rect = Rect::new(
            b.x.into(),
            b.y.into(),
            (b.x + b.width).into(),
            (b.y + b.height).into(),
        );
        self.scene
            .fill_path(&rect.to_rounded_rect(f64::from(radius)).to_path(0.1));
    }
}

fn srgb(rgb: u32) -> AlphaColor<Srgb> {
    let [_, r, g, b] = rgb.to_be_bytes();
    AlphaColor::from_rgb8(r, g, b)
}

impl Canvas for ScenePainter<'_> {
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
        self.scene.set_paint(gradient);
        self.fill_rounded(b, radius);
    }

    fn triangle(&mut self, a: (f32, f32), b: (f32, f32), c: (f32, f32), color: u32) {
        use PathElement::{Close, LineTo, MoveTo};
        let Ok(()) = self.fill_path(&[MoveTo(a), LineTo(b), LineTo(c), Close], color);
    }

    fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: u32) {
        self.color(color);
        self.scene.fill_rect(&Rect::new(
            x.into(),
            y.into(),
            (x + w).into(),
            (y + h).into(),
        ));
    }

    fn line(&mut self, x: f32, y: f32, x2: f32, y2: f32, width: f32, color: u32) {
        self.color(color);
        self.scene.set_stroke(Stroke::new(f64::from(width)));
        self.scene
            .stroke_path(&Line::new((x, y), (x2, y2)).to_path(0.1));
    }

    fn circle(&mut self, x: f32, y: f32, r: f32, color: u32) {
        self.color(color);
        self.scene
            .fill_path(&Circle::new((x, y), r.into()).to_path(0.1));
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
            self.scene.set_transform(
                self.transform
                    * Affine::translate((pen, baseline))
                    * Affine::scale_non_uniform(scale, -scale),
            );
            self.scene.fill_path(path);
            pen += scale * f64::from(*advance);
        }
        self.scene.set_transform(self.transform);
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
        self.scene.set_fill_rule(vello_gpu::peniko::Fill::NonZero);
        self.scene.fill_path(&native_path(path));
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
            self.scene.set_stroke(Stroke::new(f64::from(width)));
            self.scene.stroke_path(&native_path(path));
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
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "The logical rack fits the drawable and may end on a fractional pixel."
    )]
    fn bounds(&self) -> wavegraph_ui::Rect {
        wavegraph_ui::Rect {
            origin: Point::new(0, 0),
            width: self.layout.width.ceil() as u32,
            height: self.layout.height.ceil() as u32,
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
    cache: wgpu::TextureView,
    bindings: TextureBindings,
    viewport: Viewport,
    font: Font,
    scope: scope::Trace,
    channels: [scope::Trace; 4],
    monitor: scope::Monitor,
    format: wgpu::TextureFormat,
    valid: bool,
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
        let cache = cache_view(device, format, width, height);
        let mut bindings = TextureBindings::new();
        bindings.insert(FACEPLATE, cache.clone());
        // The first faceplate draw positions each visible scope from the panel layout.
        let unpositioned = Bounds::new(0., 0., 0., 0.);
        Self {
            renderer,
            resources,
            scene: Scene::new(width, height),
            cache,
            bindings,
            viewport: Viewport::new(width, height, density),
            font: Font::new(),
            scope: scope::Trace::new(scope::Screen::master(unpositioned)),
            channels: core::array::from_fn(|t| {
                scope::Trace::new(scope::Screen::channel(t, unpositioned))
            }),
            monitor: scope::Monitor::Idle,
            format,
            valid: false,
        }
    }

    pub(crate) fn viewport(&self) -> Viewport {
        self.viewport
    }

    pub(crate) fn surface_size(&self) -> (u32, u32) {
        (self.scene.width().into(), self.scene.height().into())
    }

    pub(crate) fn resize(&mut self, device: &wgpu::Device, width: u16, height: u16, density: f64) {
        if self.scene.width() != width || self.scene.height() != height {
            self.scene.reset_and_resize(width, height);
            self.cache = cache_view(device, self.format, width, height);
            self.bindings.insert(FACEPLATE, self.cache.clone());
        } else if self.viewport.density == density {
            return;
        }
        self.viewport = Viewport::new(width, height, density);
        self.scope.clear();
        self.channels.iter_mut().for_each(scope::Trace::clear);
        self.valid = false;
    }

    pub(crate) fn needs_redraw(&self) -> bool {
        self.monitor.active()
    }

    pub(crate) fn invalidate(&mut self) {
        self.valid = false;
    }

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
        if !self.valid {
            self.scene.reset();
            self.scene.set_transform(transform);
            let mut painter = ScenePainter {
                scene: &mut self.scene,
                font: &mut self.font,
                transform,
                layout,
            };
            panel.draw(&mut painter, editor);
            let master = layout.master_scope();
            self.scope.position(scope::Screen::master(master));
            painter.text(master.x, master.y - 17., 10., "MASTER SCOPE", 0xABB4AE);
            self.scope.background(&mut painter);
            for (t, trace) in self.channels.iter_mut().enumerate() {
                if layout.collapsed(t) {
                    trace.clear();
                } else {
                    trace.position(scope::Screen::channel(t, layout.channel_scope(t)));
                    trace.background(&mut painter);
                }
            }
            render(
                &mut self.renderer,
                &mut self.resources,
                &self.scene,
                device,
                queue,
                &self.cache,
                &TextureBindings::new(),
            )?;
            self.valid = true;
        }

        self.scene.reset();
        self.scene.set_paint(Image {
            image: ImageSource::external_texture(FACEPLATE, TextureRegion::Full, false),
            sampler: Default::default(),
        });
        self.scene.fill_rect(&Rect::new(
            0.,
            0.,
            self.scene.width().into(),
            self.scene.height().into(),
        ));
        self.scene.set_transform(transform);
        let playback = self.update_scopes(editor, playback, panel);
        let mut painter = ScenePainter {
            scene: &mut self.scene,
            font: &mut self.font,
            transform,
            layout,
        };
        panel.draw_playback(&mut painter, editor, &playback);
        self.scope.draw(&mut painter);
        for (t, trace) in self.channels.iter().enumerate() {
            if !layout.collapsed(t) {
                trace.draw(&mut painter);
            }
        }
        render(
            &mut self.renderer,
            &mut self.resources,
            &self.scene,
            device,
            queue,
            target,
            &self.bindings,
        )
    }

    fn update_scopes(&mut self, editor: &Editor, playback: Playback, panel: &Panel) -> Playback {
        let layout = panel.layout();
        let scale = self.viewport.mapping.scale();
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
            .waveform()
            .is_some_and(|w| self.scope.update(&w, scale));
        for (input, trace) in self.channels.iter_mut().enumerate() {
            if !layout.collapsed(input)
                && let Some(waveform) = editor.mixer_waveform(input)
            {
                fresh |= trace.update(&waveform, scale);
            }
        }
        if playback.step.is_none() {
            let signal = above_floor
                || self.scope.visible_signal(scale)
                || self
                    .channels
                    .iter()
                    .any(|trace| trace.visible_signal(scale));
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

/// The rack meters cover the top 48 dB.
pub(crate) fn above_meter_floor(playback: &Playback) -> bool {
    playback
        .peaks
        .iter()
        .chain(&playback.mixer_peaks)
        .any(|&p| p > 0.00398)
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
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        })
        .create_view(&Default::default())
}

fn render(
    renderer: &mut Renderer,
    resources: &mut Resources,
    scene: &Scene,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    target: &wgpu::TextureView,
    bindings: &TextureBindings,
) -> Result<(), Box<dyn Error>> {
    let mut encoder = device.create_command_encoder(&Default::default());
    renderer.render(
        scene,
        resources,
        &mut encoder,
        RenderTarget {
            view: target,
            depth_view: None,
        },
        bindings,
        RenderOptions::default(),
    )?;
    queue.submit([encoder.finish()]);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paint_and_input_share_the_full_drawable_at_every_density() {
        for (w, h, density) in [
            (1264, 806, 1.),
            (1920, 1080, 1.),
            (1920, 930, 1.5),
            (2528, 1612, 2.),
            (850, 900, 1.),
            (1120, 500, 2.),
        ] {
            let viewport = Viewport::new(w, h, density);
            let (width, height) = viewport.logical_size;
            let layout = RackLayout::new(width, height);
            let screen = viewport.transform() * vello_gpu::kurbo::Point::new(730., 515.);
            assert_eq!(viewport.point(screen.x, screen.y), (730., 515.));
            assert_eq!(
                viewport.point(w.into(), h.into()),
                (layout.width, layout.height)
            );
        }
    }

    #[test]
    fn desktop_space_grows_at_the_displays_logical_density() {
        let desktop = Viewport::new(1920, 1080, 1.);
        let retina = Viewport::new(3840, 2160, 2.);
        assert_eq!(desktop.logical_size, (1920., 1080.));
        assert_eq!(retina.logical_size, desktop.logical_size);
    }
}
