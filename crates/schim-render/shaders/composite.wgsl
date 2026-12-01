// Composites the vello annotation layer over an optional GPU-resident screenshot base.
//
// The screenshot never enters vello's image atlas: it is sampled straight from its own
// texture here, and the (unpremultiplied) vello layer is blended over it source-over.

struct Params {
    // Destination rectangle of the base in target pixels: x0, y0, x1, y1.
    dest: vec4<f32>,
    // Matching source rectangle in normalised base-texture coordinates: u0, v0, u1, v1.
    src: vec4<f32>,
    has_base: u32,
    _pad0: u32,
    _pad1: u32,
    _pad2: u32,
};

@group(0) @binding(0) var t_layer: texture_2d<f32>;
@group(0) @binding(1) var t_base: texture_2d<f32>;
@group(0) @binding(2) var s_base: sampler;
@group(0) @binding(3) var<uniform> params: Params;

@vertex
fn vs_main(@builtin(vertex_index) idx: u32) -> @builtin(position) vec4<f32> {
    var pos = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    return vec4<f32>(pos[idx], 0.0, 1.0);
}

@fragment
fn fs_main(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    let p = frag.xy;
    let layer = textureLoad(t_layer, vec2<i32>(p), 0);

    var base = vec4<f32>(0.0);
    if params.has_base == 1u
        && p.x >= params.dest.x && p.x < params.dest.z
        && p.y >= params.dest.y && p.y < params.dest.w {
        let t = (p - params.dest.xy) / (params.dest.zw - params.dest.xy);
        let uv = mix(params.src.xy, params.src.zw, t);
        base = textureSampleLevel(t_base, s_base, uv, 0.0);
    }

    // Source-over with unpremultiplied inputs and output (vello writes separated alpha).
    let a = layer.a + base.a * (1.0 - layer.a);
    let rgb = (layer.rgb * layer.a + base.rgb * base.a * (1.0 - layer.a)) / max(a, 1e-6);
    return vec4<f32>(rgb, a);
}
