use super::*;
use core::num::NonZeroUsize;
use std::sync::mpsc;
use wavegraph_media::waveform::PeakPyramid;

#[test]
fn neighboring_strips_share_one_colored_edge_and_cap_the_partial_bin() {
    let strip = Strips::new(128, 0x00123456);
    let end = 128 * BINS + 49;
    let mut peaks = PeakWindow {
        first_frame: 0,
        frames_per_peak: 128,
        analyzed_frames: end,
        peaks: vec![(-500, 900); BINS + 1],
    };
    let left = strip.vertices(&peaks, &[], end);
    peaks.first_frame = 128 * BINS;
    peaks.peaks.truncate(1);
    let right = strip.vertices(&peaks, &[], end);
    assert_eq!(
        &left[left.len() - 2 * VERTEX_BYTES..],
        &right[..2 * VERTEX_BYTES]
    );
    let cap = &right[2 * VERTEX_BYTES..];
    assert_eq!(cap[..4], clock(end).to_le_bytes());
    assert_eq!(&cap[8..12], &[0x12, 0x34, 0x56, 255]);
    peaks.peaks[0] = (0, 0);
    assert!(strip.vertices(&peaks, &[], end).is_empty());
}

// Run explicitly on a Metal, Vulkan, or DX12 host, including a Vulkan
// software implementation. Readback is confined to this test.
#[test]
#[ignore = "requires a graphics adapter"]
fn gpu_draw_reuses_vertices_and_scales_the_colored_envelope() {
    let instance = wgpu::Instance::default();
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))
        .expect("graphics adapter");
    let (device, queue) =
        pollster::block_on(adapter.request_device(&Default::default())).expect("device");
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let mut lane = MeshLane::new(&device, format, 1);
    let mut view = MeshView {
        frame: BINS * DETAIL_FRAMES,
        frames: 3 * BINS * DETAIL_FRAMES,
        span: 8192,
        width: 64,
        gain: 1.,
        deck_color: 0,
    };
    let source = Arc::new(Waveform::default());
    let mut colors = vec![[100, 0, 0]; 3 * BINS];
    colors[BINS..].fill([0, 0, 100]);
    source.replace_complete(
        PeakPyramid::from_peaks(
            NonZeroUsize::new(DETAIL_FRAMES).expect("nonzero"),
            view.frames,
            vec![(-16384, 16384); 3 * BINS],
        )
        .expect("valid peaks"),
        colors,
    );
    assert!(lane.prepare(&device, &queue, Some(&source), view));
    let first = lane.strips.by_start[&0]
        .vertices
        .as_ref()
        .expect("first strip")
        .0
        .clone();
    let image = pixels(&device, &queue, &lane);
    let center_row = &image[32 * 256..33 * 256];
    assert_eq!(&center_row[4..7], &band_color([100, 0, 0]));
    assert_eq!(&center_row[248..251], &band_color([0, 0, 100]));
    let full = height(&image);
    assert!((28..=30).contains(&full));
    view.gain = 0.5;
    view.frame += 1;
    assert!(lane.prepare(&device, &queue, Some(&source), view));
    assert_eq!(
        first,
        lane.strips.by_start[&0]
            .vertices
            .as_ref()
            .expect("same strip")
            .0
    );
    assert!((14..=16).contains(&height(&pixels(&device, &queue, &lane))));
    view.gain = 0.;
    assert!(lane.prepare(&device, &queue, Some(&source), view));
    assert_eq!(height(&pixels(&device, &queue, &lane)), 0);
    view.frame = view.frames;
    assert!(lane.prepare(&device, &queue, Some(&source), view));
    assert!(!lane.strips.by_start.contains_key(&0));
    assert!(lane.prepare(&device, &queue, None, view));
    assert!(lane.strips.by_start.is_empty());

    // The geometry from an older cache stays put while fresh PCM adds color.
    let pcm = [[0, 192, 0, 64]; DETAIL_FRAMES * 2];
    let legacy = Arc::new(Waveform::default());
    let mut peaks = PeakPyramid::default();
    peaks.append(&pcm);
    legacy.restore_for_band_analysis(peaks);
    let view = MeshView {
        gain: 1.,
        frame: DETAIL_FRAMES,
        span: pcm.len(),
        frames: pcm.len(),
        deck_color: 0x112233,
        ..view
    };
    assert!(lane.prepare(&device, &queue, Some(&legacy), view));
    assert_eq!(
        &pixels(&device, &queue, &lane)[32 * 256..32 * 256 + 3],
        &[0x11, 0x22, 0x33]
    );
    legacy.append(&pcm);
    assert!(lane.prepare(&device, &queue, Some(&legacy), view));
    let (_, bands) = legacy
        .read_detail(0..pcm.len(), 2)
        .expect("upgraded colors");
    assert_eq!(
        &pixels(&device, &queue, &lane)[32 * 256..32 * 256 + 3],
        &band_color(bands[0])
    );
}

fn height(image: &[u8]) -> usize {
    image
        .as_chunks::<256>()
        .0
        .iter()
        .filter(|row| row[4 * 32 + 3] != 0)
        .count()
}

fn pixels(device: &wgpu::Device, queue: &wgpu::Queue, lane: &MeshLane) -> Vec<u8> {
    const SIZE: wgpu::Extent3d = wgpu::Extent3d {
        width: 64,
        height: 64,
        depth_or_array_layers: 1,
    };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: SIZE,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let target = texture.create_view(&Default::default());
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 64 * 256,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &target,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        lane.draw(&mut pass);
    }
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &readback,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(256),
                rows_per_image: None,
            },
        },
        SIZE,
    );
    queue.submit([encoder.finish()]);
    let (send, receive) = mpsc::channel();
    readback.map_async(wgpu::MapMode::Read, .., move |result| {
        send.send(result).expect("readback receiver")
    });
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("poll device");
    receive
        .recv()
        .expect("readback completion")
        .expect("mapped output");
    readback
        .get_mapped_range(..)
        .expect("mapped bytes")
        .to_vec()
}
