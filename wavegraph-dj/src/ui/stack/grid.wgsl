// Backgrounds, ticks, and markers are instanced rectangles from the same
// transport snapshot as the mesh. The two draw ranges surround the waveforms.
struct Vertex {
    @builtin(position) at: vec4<f32>,
    @location(0) color: vec4<f32>,
}

@vertex
fn vs(@builtin(vertex_index) id: u32, @location(0) bounds: vec4<f32>,
      @location(1) color: vec4<f32>) -> Vertex {
    let xy = vec2(f32(id & 1u), f32(id >> 1u));
    return Vertex(vec4(mix(bounds.xy, bounds.zw, xy), 0., 1.), color);
}

@fragment
fn fs(in: Vertex) -> @location(0) vec4<f32> {
    return in.color;
}
