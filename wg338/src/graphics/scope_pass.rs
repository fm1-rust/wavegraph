//! Draw the five oscilloscope traces over the finished rack frame.

const SCOPE_COUNT: usize = 5;
const PEAK_BYTES_PER_SCOPE: usize = 1024 * size_of::<u32>();
// A padded viewport followed by three vec4s per scope, matching scope.wgsl.
const UNIFORM_BYTES: usize = (4 + 12 * SCOPE_COUNT) * size_of::<f32>();

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct ScopeParams {
    pub(super) rect: [f32; 4],
    pub(super) ink_gain: [f32; 4],
    pub(super) shape: [f32; 4],
}

pub(super) struct ScopePass {
    pipeline: wgpu::RenderPipeline,
    bindings: wgpu::BindGroup,
    uniforms: wgpu::Buffer,
    peaks: wgpu::Buffer,
    last_frame: Option<([u16; 2], [ScopeParams; SCOPE_COUNT])>,
}

impl ScopePass {
    pub(super) fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("WG-338 scope shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("scope.wgsl").into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("WG-338 scopes"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("WG-338 scope frame"),
            size: UNIFORM_BYTES as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let peaks = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("WG-338 scope peaks"),
            size: (SCOPE_COUNT * PEAK_BYTES_PER_SCOPE) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("WG-338 scope inputs"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniforms.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: peaks.as_entire_binding(),
                },
            ],
        });
        Self {
            pipeline,
            bindings,
            uniforms,
            peaks,
            last_frame: None,
        }
    }

    pub(super) fn upload_peaks(&self, queue: &wgpu::Queue, index: usize, peaks: &[u8]) {
        assert!(index < SCOPE_COUNT && peaks.len() <= PEAK_BYTES_PER_SCOPE);
        assert!(peaks.len().is_multiple_of(size_of::<u32>()));
        let start = index
            .checked_mul(PEAK_BYTES_PER_SCOPE)
            .expect("scope slot fits in the peak buffer") as u64;
        queue.write_buffer(&self.peaks, start, peaks);
    }

    fn update_uniforms(
        &mut self,
        queue: &wgpu::Queue,
        viewport: [u16; 2],
        scopes: [ScopeParams; SCOPE_COUNT],
    ) {
        if self.last_frame == Some((viewport, scopes)) {
            return;
        }
        let mut frame = [0; UNIFORM_BYTES];
        let header = [f32::from(viewport[0]), f32::from(viewport[1]), 0., 0.];
        let scope_fields = scopes
            .into_iter()
            .flat_map(|scope| [scope.rect, scope.ink_gain, scope.shape])
            .flatten();
        let fields = header.into_iter().chain(scope_fields);
        let (words, _) = frame.as_chunks_mut::<{ size_of::<f32>() }>();
        for (bytes, value) in words.iter_mut().zip(fields) {
            bytes.copy_from_slice(&value.to_le_bytes());
        }
        queue.write_buffer(&self.uniforms, 0, &frame);
        self.last_frame = Some((viewport, scopes));
    }

    pub(super) fn draw(
        &mut self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        viewport: [u16; 2],
        scopes: [ScopeParams; SCOPE_COUNT],
    ) {
        self.update_uniforms(queue, viewport, scopes);
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("WG-338 scope overlay"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bindings, &[]);
        pass.draw(0..6, 0..5);
    }
}
