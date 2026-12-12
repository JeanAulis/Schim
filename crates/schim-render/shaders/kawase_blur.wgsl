struct BlurParams {
    width: u32,
    height: u32,
    offset: f32,
    start_x: u32,
    start_y: u32,
};

@group(0) @binding(0) var t_src: texture_2d<f32>;
@group(0) @binding(1) var s_linear: sampler;
@group(0) @binding(2) var t_dst: texture_storage_2d<rgba8unorm, write>;
@group(0) @binding(3) var<uniform> params: BlurParams;

@compute @workgroup_size(8, 8)
fn cs_main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if gid.x >= params.width || gid.y >= params.height {
        return;
    }
    let dims = vec2<f32>(textureDimensions(t_src));
    let uv = (vec2<f32>(f32(gid.x + params.start_x), f32(gid.y + params.start_y)) + vec2<f32>(0.5, 0.5)) / dims;
    let d = (params.offset + 0.5) / dims;

    var acc = textureSampleLevel(t_src, s_linear, uv, 0.0) * 0.2;
    acc += textureSampleLevel(t_src, s_linear, clamp(uv + vec2<f32>(-d.x, -d.y), vec2<f32>(0.0), vec2<f32>(1.0)), 0.0) * 0.2;
    acc += textureSampleLevel(t_src, s_linear, clamp(uv + vec2<f32>( d.x, -d.y), vec2<f32>(0.0), vec2<f32>(1.0)), 0.0) * 0.2;
    acc += textureSampleLevel(t_src, s_linear, clamp(uv + vec2<f32>(-d.x,  d.y), vec2<f32>(0.0), vec2<f32>(1.0)), 0.0) * 0.2;
    acc += textureSampleLevel(t_src, s_linear, clamp(uv + vec2<f32>( d.x,  d.y), vec2<f32>(0.0), vec2<f32>(1.0)), 0.0) * 0.2;

    textureStore(t_dst, vec2<i32>(i32(gid.x), i32(gid.y)), acc);
}
