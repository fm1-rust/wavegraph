// Subtract on the audio clock before projecting the small delta to clip space.
struct View {
    frame: u32,
    clip_units_per_frame: f32,
    amplitude: f32,
    srgb_target: u32,
}
@group(0) @binding(0) var<uniform> view: View;
struct Vertex {
    @builtin(position) position: vec4f,
    @location(0) ink: vec3f,
}
@vertex
fn vs(@location(0) frame: u32, @location(1) level: vec2f,
      @location(2) rgba: vec4f) -> Vertex {
    let delta = bitcast<i32>(frame - view.frame);
    var ink = rgba.rgb;
    if view.srgb_target != 0u {
        ink = select(pow((ink + 0.055) / 1.055, vec3f(2.4)), ink / 12.92, ink <= vec3f(0.04045));
    }
    return Vertex(vec4f(f32(delta) * view.clip_units_per_frame,
                        level.x * view.amplitude, 0.0, 1.0), ink);
}
@fragment
fn fs(vertex: Vertex) -> @location(0) vec4f {
    return vec4f(vertex.ink, 1.0);
}
