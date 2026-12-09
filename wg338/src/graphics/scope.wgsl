// One instance covers the glass of one oscilloscope in physical pixels.
struct Scope {
    rect: vec4<f32>,
    ink_gain: vec4<f32>,
    // Number of bins, horizontal inset, vertical amplitude, half stroke width.
    shape: vec4<f32>,
}

struct Params {
    viewport: vec2<f32>,
    padding: vec2<f32>,
    scopes: array<Scope, 5>,
}

@group(0) @binding(0) var<uniform> params: Params;
// One 1024-sample sweep per scope. Each word holds signed PCM16 low/high peaks.
@group(0) @binding(1) var<storage, read> peaks: array<u32>;

struct Vertex {
    @builtin(position) position: vec4<f32>,
    @location(0) @interpolate(flat) scope_id: u32,
}

@vertex
fn vs_main(@builtin(vertex_index) vertex: u32, @builtin(instance_index) scope_id: u32) -> Vertex {
    let corners = array<vec2<f32>, 6>(
        vec2(0., 0.), vec2(0., 1.), vec2(1., 0.),
        vec2(1., 0.), vec2(0., 1.), vec2(1., 1.),
    );
    let s = params.scopes[scope_id];
    if s.shape.x == 0. {
        return Vertex(vec4(-2., -2., 0., 1.), scope_id);
    }
    let pixel = s.rect.xy + s.rect.zw * corners[vertex];
    let ndc = pixel / params.viewport * vec2(2., -2.) + vec2(-1., 1.);
    return Vertex(vec4(ndc, 0., 1.), scope_id);
}

// The first result is the upper edge on screen, the second the lower edge.
fn peak_y(scope_id: u32, bin: u32, s: Scope) -> vec2<f32> {
    let packed = peaks[scope_id * 1024u + bin];
    let high = bitcast<i32>(packed) >> 16u;
    let low = bitcast<i32>(packed << 16u) >> 16u;
    let values = clamp(vec2(f32(high), f32(low)) * (s.ink_gain.w / 32768.), vec2(-1.), vec2(1.));
    return vec2(0.5 * s.rect.w) - s.shape.z * values;
}

fn distance_squared(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> f32 {
    let ab = b - a;
    let t = clamp(dot(p - a, ab) / max(dot(ab, ab), 1e-10), 0., 1.);
    let delta = p - (a + t * ab);
    return dot(delta, delta);
}

@fragment
fn fs_main(input: Vertex) -> @location(0) vec4<f32> {
    let s = params.scopes[input.scope_id];
    let p = input.position.xy - s.rect.xy;
    let count = u32(s.shape.x);
    // A one-bin sweep (including idle DC) spans the glass at a constant level.
    let segments = max(count, 2u) - 1u;
    let left = s.shape.y;
    let dx = max(s.rect.z - 2. * left, 0.001) / f32(segments);
    let fringe = s.shape.w + 0.5;
    let last = f32(segments - 1u);
    let first_segment = u32(clamp(floor((p.x - left - fringe) / dx), 0., last));
    let last_segment = u32(clamp(floor((p.x - left + fringe) / dx), 0., last));

    // Evaluate only segments within reach of this pixel. The minimum distance
    // rounds joins and caps without darkening the pixels where segments meet.
    var edge_distance2 = 1e20;
    var inside = false;
    var y0 = peak_y(input.scope_id, first_segment, s);
    for (var i = first_segment; i <= last_segment; i++) {
        let x0 = left + f32(i) * dx;
        let x1 = x0 + dx;
        let y1 = peak_y(input.scope_id, min(i + 1u, count - 1u), s);
        edge_distance2 = min(edge_distance2, distance_squared(p, vec2(x0, y0.x), vec2(x1, y1.x)));
        edge_distance2 = min(edge_distance2, distance_squared(p, vec2(x0, y0.y), vec2(x1, y1.y)));
        if i == 0u {
            edge_distance2 = min(edge_distance2, distance_squared(p, vec2(x0, y0.x), vec2(x0, y0.y)));
        }
        if i == segments - 1u {
            edge_distance2 = min(edge_distance2, distance_squared(p, vec2(x1, y1.x), vec2(x1, y1.y)));
        }
        if p.x >= x0 && p.x <= x1 {
            let band = mix(y0, y1, (p.x - x0) / dx);
            inside = inside || (p.y >= band.x && p.y <= band.y);
        }
        y0 = y1;
    }
    let d = sqrt(edge_distance2);
    let coverage = clamp(fringe - select(d, -d, inside), 0., 1.);
    return vec4(s.ink_gain.xyz, coverage);
}
