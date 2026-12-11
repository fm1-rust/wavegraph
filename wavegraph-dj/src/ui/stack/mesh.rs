//! Retained triangle strips for a GPU surface owned by the scrolling lanes.

use alloc::{collections::BTreeMap, sync::Arc, vec::Vec};
use core::ops::Range;
use wavegraph_media::waveform::{DETAIL_FRAMES, PeakWindow, Waveform};
use wgpu::util::DeviceExt;

use super::color::band_color;

const BINS: usize = 128;
const VERTEX_BYTES: usize = 12;
const ATTRIBUTES: [wgpu::VertexAttribute; 3] =
    wgpu::vertex_attr_array![0 => Uint32, 1 => Snorm16x2, 2 => Unorm8x4];

#[derive(Clone, Copy, Debug)]
pub(crate) struct MeshView {
    pub(crate) frame: usize,
    pub(crate) frames: usize,
    pub(crate) span: usize,
    pub(crate) width: u32,
    pub(crate) gain: f32,
    pub(crate) deck_color: u32,
}

// The shader subtracts these clocks modulo 2^32 before converting the small
// signed difference to pixels. Long tracks retain single-frame precision.
#[allow(
    clippy::cast_possible_truncation,
    reason = "The GPU needs only the low clock word."
)]
fn clock(frame: usize) -> u32 {
    frame as u32
}

struct Strip {
    prefix: usize,
    colored: bool,
    band_end: usize,
    vertices: Option<(wgpu::Buffer, u32)>,
}

struct Strips {
    stride: usize,
    deck_color: u32,
    by_start: BTreeMap<usize, Strip>,
}

impl Strips {
    fn new(stride: usize, deck_color: u32) -> Self {
        Self {
            stride,
            deck_color,
            by_start: BTreeMap::new(),
        }
    }

    // Adjacent strips meet at a shared bin midpoint. The first and last also
    // get caps at the real endpoints, including an incomplete final bin.
    fn vertices(&self, data: &PeakWindow, bands: &[[u16; 3]], end: usize) -> Vec<u8> {
        let mut bytes = Vec::with_capacity((BINS + 3) * 2 * VERTEX_BYTES);
        let mut all_flat = true;
        let [_, r, g, b] = self.deck_color.to_be_bytes();
        for (index, &(lo, hi)) in data.peaks.iter().enumerate() {
            let start = data
                .first_frame
                .saturating_add(index.saturating_mul(data.frames_per_peak));
            if start >= end {
                break;
            }
            let next = start.saturating_add(data.frames_per_peak).min(end);
            let [r, g, b] = bands.get(index).copied().map_or([r, g, b], band_color);
            let mut column = |position| {
                for amplitude in [hi, lo] {
                    bytes.extend_from_slice(&clock(position).to_le_bytes());
                    bytes.extend_from_slice(&amplitude.to_le_bytes());
                    bytes.extend_from_slice(&[0, 0, r, g, b, 255]);
                }
            };
            if start == 0 {
                column(0);
            }
            column(start.midpoint(next));
            if next == end && index < BINS {
                column(end);
            }
            all_flat &= lo == hi;
        }
        if all_flat {
            bytes.clear();
        }
        bytes
    }

    fn retain_visible(&mut self, range: &Range<usize>, available: usize) {
        let span = self.stride.saturating_mul(BINS);
        self.by_start.retain(|&start, strip| {
            start < range.end
                && start.saturating_add(span) > range.start
                && strip.prefix <= available
        });
    }

    fn update(
        &mut self,
        device: &wgpu::Device,
        source: &Waveform,
        range: &Range<usize>,
        available: usize,
    ) -> bool {
        let span = self.stride.saturating_mul(BINS);
        let mut ready = true;
        let band_frames = source.band_frames();
        #[expect(
            clippy::arithmetic_side_effects,
            reason = "The positive strip span rounds down to an aligned frame."
        )]
        let first = range.start / span * span;
        for start in (first..range.end).step_by(span) {
            let bins_end = start.saturating_add(span).saturating_add(self.stride);
            let prefix = bins_end.min(available);
            // Old peak-only analyses backfill color after publishing their full shape.
            // A window gains colors once its final contributing bin has arrived.
            if self.by_start.get(&start).is_some_and(|strip| {
                strip.prefix == prefix && strip.colored == (band_frames >= strip.band_end)
            }) {
                continue;
            }
            let Some((peaks, bands)) = source.read_detail(start..bins_end, BINS + 1) else {
                ready = false;
                continue;
            };
            let end = available.min(peaks.analyzed_frames);
            let bytes = self.vertices(&peaks, &bands, end);
            let vertices = (!bytes.is_empty()).then(|| {
                let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("WaveGraph DJ peak strip"),
                    contents: &bytes,
                    usage: wgpu::BufferUsages::VERTEX,
                });
                let count = u32::try_from(bytes.len() / VERTEX_BYTES).expect("one bounded strip");
                (buffer, count)
            });
            self.by_start.insert(
                start,
                Strip {
                    prefix: bins_end.min(end),
                    colored: !bands.is_empty(),
                    band_end: peaks.end_frame(),
                    vertices,
                },
            );
            tracing::trace!(
                start,
                upload_bytes = bytes.len(),
                "prepared waveform mesh strip"
            );
        }
        ready
    }
}

pub(crate) struct MeshLane {
    pipeline: wgpu::RenderPipeline,
    uniform: wgpu::Buffer,
    bindings: wgpu::BindGroup,
    source: Option<Arc<Waveform>>,
    strips: Strips,
    srgb: bool,
    last_uniform: Option<[u32; 4]>,
}

impl MeshLane {
    pub(crate) fn new(device: &wgpu::Device, format: wgpu::TextureFormat, samples: u32) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("WaveGraph DJ peak mesh"),
            source: wgpu::ShaderSource::Wgsl(include_str!("mesh.wgsl").into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("WaveGraph DJ peak mesh"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: VERTEX_BYTES as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &ATTRIBUTES,
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                ..Default::default()
            },
            multisample: wgpu::MultisampleState {
                count: samples,
                ..Default::default()
            },
            depth_stencil: None,
            multiview_mask: None,
            cache: None,
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("WaveGraph DJ lane transform"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("WaveGraph DJ lane transform"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            }],
        });
        Self {
            pipeline,
            uniform,
            bindings,
            source: None,
            strips: Strips::new(DETAIL_FRAMES, 0),
            srgb: format.is_srgb(),
            last_uniform: None,
        }
    }

    #[allow(
        clippy::cast_precision_loss,
        reason = "Only the visible time span is converted to clip units."
    )]
    pub(crate) fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        waveform: Option<&Arc<Waveform>>,
        view: MeshView,
    ) -> bool {
        let Some(source) = waveform else {
            self.source = None;
            self.strips.by_start.clear();
            return true;
        };
        if self
            .source
            .as_ref()
            .is_none_or(|old| !Arc::ptr_eq(old, source))
        {
            self.source = Some(source.clone());
            self.strips.by_start.clear();
        }
        if view.width == 0 || view.span == 0 {
            self.strips.by_start.clear();
            return true;
        }
        let uniform = [
            clock(view.frame),
            (2. / view.span as f32).to_bits(),
            (0.92 * view.gain).to_bits(),
            u32::from(self.srgb),
        ];
        if self.last_uniform != Some(uniform) {
            queue.write_buffer(
                &self.uniform,
                0,
                uniform.map(u32::to_le_bytes).as_flattened(),
            );
            self.last_uniform = Some(uniform);
        }

        let available = source.frames().min(view.frames);
        let stride = view
            .span
            .div_ceil(view.width as usize)
            .max(DETAIL_FRAMES)
            .next_power_of_two();
        // Include the midpoint just left of the viewport so the first visible
        // slope survives when most of its owning strip has scrolled away.
        let half = view.span.div_ceil(2);
        let visible = view.frame.saturating_sub(half).saturating_sub(stride / 2)
            ..view.frame.saturating_add(half).min(available);
        self.strips.retain_visible(&visible, available);
        if visible.is_empty() {
            self.strips.by_start.clear();
            return true;
        }
        if (self.strips.stride, self.strips.deck_color) == (stride, view.deck_color) {
            return self.strips.update(device, source, &visible, available);
        }
        let mut replacement = Strips::new(stride, view.deck_color);
        let ready = replacement.update(device, source, &visible, available);
        if ready || self.strips.by_start.is_empty() {
            self.strips = replacement;
        }
        ready
    }

    pub(crate) fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bindings, &[]);
        for (buffer, count) in self
            .strips
            .by_start
            .values()
            .filter_map(|strip| strip.vertices.as_ref())
        {
            pass.set_vertex_buffer(0, buffer.slice(..));
            pass.draw(0..*count, 0..1);
        }
    }
}

#[cfg(test)]
mod tests;
