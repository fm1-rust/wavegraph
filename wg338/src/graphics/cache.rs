//! Native-resolution rack pixels with and without editable controls.
use super::*;

pub(super) enum RackFrame {
    Cached(f64),
    Rebuilt,
    Reflowed,
}

pub(super) struct RackImage {
    view: wgpu::TextureView,
    pub(super) bindings: TextureBindings,
}

impl RackImage {
    pub(super) fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        width: u16,
        height: u16,
    ) -> Self {
        let view = cache_view(device, format, width, height);
        let mut bindings = TextureBindings::new();
        bindings.insert(FACEPLATE, view.clone());
        Self { view, bindings }
    }

    fn extent(&self) -> Rect {
        let texture = self.view.texture();
        Rect::new(0., 0., texture.width().into(), texture.height().into())
    }

    fn blit(&self, scene: &mut Scene, scale: f64) {
        blit(scene, Affine::scale(scale), self.extent());
    }

    fn fit(&mut self, device: &wgpu::Device, format: wgpu::TextureFormat, scene: &Scene) {
        let (w, h) = (scene.width(), scene.height());
        let target = self.view.texture();
        if (target.width(), target.height()) != (w.into(), h.into()) {
            *self = Self::new(device, format, w, h);
        }
    }

    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "Pixel bounds are rounded outwards and intersected with the texture extent."
    )]
    fn copy_to(&self, dest: &RackImage, encoder: &mut wgpu::CommandEncoder, pixels: Rect) {
        let rect = pixels.intersect(self.extent());
        if rect.is_zero_area() {
            return;
        }
        let origin = wgpu::Origin3d {
            x: rect.x0 as u32,
            y: rect.y0 as u32,
            z: 0,
        };
        let mut source = self.view.texture().as_image_copy();
        source.origin = origin;
        let mut target = dest.view.texture().as_image_copy();
        target.origin = origin;
        encoder.copy_texture_to_texture(
            source,
            target,
            wgpu::Extent3d {
                width: rect.width() as u32,
                height: rect.height() as u32,
                depth_or_array_layers: 1,
            },
        );
    }
}

#[derive(Default)]
pub(super) struct Damage {
    pub(super) faces: [bool; 4],
    pub(super) footer: bool,
}

impl Damage {
    fn affects(&self, control: Control) -> bool {
        control.track().is_some_and(|t| self.faces[t])
            || (matches!(control, Control::Devices) && self.footer)
    }

    fn any(&self) -> bool {
        self.footer || self.faces.contains(&true)
    }

    #[allow(
        clippy::arithmetic_side_effects,
        reason = "Compose the rack and face transforms in physical pixels."
    )]
    fn regions(&self, panel: &Panel, transform: Affine) -> impl Iterator<Item = Rect> {
        let layout = panel.layout();
        (0..4)
            .filter(|&t| self.faces[t])
            .map(move |t| {
                pixels(
                    transform * affine(layout.face_fit(t)),
                    layout.authored_face_bounds(t),
                )
            })
            .chain(
                self.footer
                    .then(|| pixels(transform, panel.control_area(Control::Devices).1)),
            )
    }
}

fn pixels(transform: Affine, b: Bounds) -> Rect {
    transform
        .transform_rect_bbox(Rect::from_origin_size(
            (b.x, b.y),
            (f64::from(b.width), f64::from(b.height)),
        ))
        .expand()
}

impl RackRenderer {
    pub(super) fn replace_backdrop(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        sampled_backdrop: bool,
    ) -> Result<(), Box<dyn Error>> {
        let empty = TextureBindings::new();
        let (target, bindings) = if sampled_backdrop {
            (&mut self.controls, &self.backdrop.bindings)
        } else {
            (&mut self.backdrop, &empty)
        };
        target.fit(device, self.format, &self.scene);
        let mut encoder = device.create_command_encoder(&Default::default());
        render(
            &mut self.renderer,
            &mut self.resources,
            &self.scene,
            &mut encoder,
            &target.view,
            bindings,
            clear_target(),
        )?;
        queue.submit([encoder.finish()]);
        if sampled_backdrop {
            core::mem::swap(&mut self.backdrop, &mut self.controls);
        }
        Ok(())
    }

    pub(super) fn refresh_regions(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        panel: &Panel,
        editor: &Editor,
    ) -> Result<(), Box<dyn Error>> {
        if !self.damage.any() {
            return Ok(());
        }
        let transform = self.viewport.transform();
        let layout = panel.layout();
        let mut clip = BezPath::new();
        for area in self.damage.regions(panel, transform) {
            clip.extend(area.path_elements(0.1));
        }
        // Integer pixel edges preserve adjoining artwork at fractional scales.
        // The chrome supplies the exact background behind antialiased edges.
        self.scene.push_clip_path(&clip);
        let mut painter = ScenePainter::new(&mut self.scene, &mut self.font, layout, transform);
        painter.chrome(panel, editor, &self.scope);
        painter.scene.pop_clip();
        for (t, &changed) in self.damage.faces.iter().enumerate() {
            if changed {
                painter.set_face(Some(layout.face_fit(t)));
                self.faces[t].paint(
                    &mut painter,
                    panel,
                    editor,
                    t,
                    self.viewport.view.is_compact(),
                    &self.channels[t],
                );
            }
        }
        let mut encoder = device.create_command_encoder(&Default::default());
        render(
            &mut self.renderer,
            &mut self.resources,
            &self.scene,
            &mut encoder,
            &self.backdrop.view,
            &TextureBindings::new(),
            TargetInit::SrcOver,
        )?;
        if self.values.is_some() {
            for area in self.damage.regions(panel, transform) {
                self.backdrop.copy_to(&self.controls, &mut encoder, area);
            }
        }
        queue.submit([encoder.finish()]);
        self.scene.reset();
        Ok(())
    }

    /// Use the finished rack as the frame's sole texture whenever its pixels
    /// are current. Reflowed frames draw controls at the new hit targets.
    pub(super) fn draw_controls(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        panel: &Panel,
        values: ControlValues,
        frame: RackFrame,
    ) -> Result<bool, Box<dyn Error>> {
        if let RackFrame::Cached(scale) = frame {
            // A fold can produce a new native backdrop in mid-drag. Defer
            // filling its second full-size texture until geometry settles.
            if scale == 1.
                && (self.values.is_some() || (self.refine_at.is_none() && self.monitor.active()))
                && (self.values != Some(values) || self.damage.any())
            {
                self.controls.fit(device, self.format, &self.scene);
                let mut encoder = device.create_command_encoder(&Default::default());
                if self.values.is_none() {
                    self.backdrop
                        .copy_to(&self.controls, &mut encoder, self.backdrop.extent());
                }
                self.paint_values(panel, &values, Some(&mut encoder));
                render(
                    &mut self.renderer,
                    &mut self.resources,
                    &self.scene,
                    &mut encoder,
                    &self.controls.view,
                    &TextureBindings::new(),
                    TargetInit::SrcOver,
                )?;
                queue.submit([encoder.finish()]);
                self.values = Some(values);
                self.damage = Damage::default();
                self.scene.reset();
            }
            if self.values == Some(values) {
                self.controls.blit(&mut self.scene, scale);
                return Ok(true);
            }
            self.backdrop.blit(&mut self.scene, scale);
        } else if matches!(frame, RackFrame::Rebuilt) {
            // Present the first exact frame immediately. Populate the second
            // texture only if this layout is used for another frame.
            self.backdrop.blit(&mut self.scene, 1.);
        }
        self.paint_values(panel, &values, None);
        Ok(false)
    }

    fn paint_values(
        &mut self,
        panel: &Panel,
        values: &ControlValues,
        mut encoder: Option<&mut wgpu::CommandEncoder>,
    ) {
        let mut painter = ScenePainter::new(
            &mut self.scene,
            &mut self.font,
            panel.layout(),
            self.viewport.transform(),
        );
        let previous = self.values.as_ref().filter(|_| encoder.is_some());
        for control in panel.controls() {
            let restore = match previous {
                Some(old) if !self.damage.affects(control) => {
                    if !control.changed(old, values) {
                        continue;
                    }
                    true
                }
                _ => false,
            };
            let (fit, area) = panel.control_area(control);
            painter.set_face(fit);
            if restore && let Some(encoder) = encoder.as_deref_mut() {
                self.backdrop
                    .copy_to(&self.controls, encoder, pixels(painter.transform, area));
            }
            panel.draw_value(&mut painter, control, values);
        }
    }
}

impl RackRenderer {
    // A dropdown spans faceplates and can cover a live scope. Composite it
    // after the scope pass. Keep one menu texture across dismissals so
    // reopening at the same scale can reuse its pixels.
    #[allow(
        clippy::arithmetic_side_effects,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "Menu bounds fit the drawable and raster dimensions are at least one pixel."
    )]
    pub(super) fn draw_preset_menu(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        panel: &Panel,
        menu: crate::panel::PresetMenu,
    ) -> Result<(), Box<dyn Error>> {
        let b = menu.bounds(panel);
        let zoom = self.viewport.zoom;
        let w = (f64::from(b.width) * zoom).ceil().max(1.) as u16;
        let h = (f64::from(b.height) * zoom).ceil().max(1.) as u16;
        if self.preset_menu.as_ref().is_none_or(|(_, image)| {
            image.view.texture().width() != u32::from(w)
                || image.view.texture().height() != u32::from(h)
        }) {
            self.preset_menu = Some((None, RackImage::new(device, self.format, w, h)));
        }
        let (last, image) = self.preset_menu.as_mut().expect("open menu texture");
        if *last != Some(menu) {
            let mut scene = Scene::new(w, h);
            let scale = Affine::scale_non_uniform(
                f64::from(w) / f64::from(b.width),
                f64::from(h) / f64::from(b.height),
            );
            menu.draw(&mut ScenePainter::new(
                &mut scene,
                &mut self.font,
                panel.layout(),
                scale,
            ));
            render(
                &mut self.renderer,
                &mut self.resources,
                &scene,
                encoder,
                &image.view,
                &TextureBindings::new(),
                clear_target(),
            )?;
            *last = Some(menu);
        }
        self.scene.reset();
        let at = self.viewport.transform()
            * Affine::translate((f64::from(b.x), f64::from(b.y)))
            * Affine::scale_non_uniform(
                f64::from(b.width) / f64::from(w),
                f64::from(b.height) / f64::from(h),
            );
        blit(&mut self.scene, at, image.extent());
        render(
            &mut self.renderer,
            &mut self.resources,
            &self.scene,
            encoder,
            target,
            &image.bindings,
            TargetInit::SrcOver,
        )
    }
}
