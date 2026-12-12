struct MosaicParams {
    width: u32,
    height: u32,
    block_size: u32,
    // Top-left of this layer inside the full screenshot, so tiles align to the same grid
    // whether the layer is the whole screen (capture) or a cropped region (pin, export).
    origin_x: u32,
    origin_y: u32,
    start_x: u32,
    start_y: u32,
    _pad2: u32,
};

@group(0) @binding(0) var t_src: texture_2d<f32>;
@group(0) @binding(1) var t_dst: texture_storage_2d<rgba8unorm, write>;
@group(0) @binding(2) var<uniform> params: MosaicParams;

fn load_global(gx: u32, gy: u32) -> vec4<f32> {
    // Map a full-frame coordinate back into this layer, clamping at the layer edges.
    let lx = clamp(i32(gx) - i32(params.origin_x), 0, i32(textureDimensions(t_src).x) - 1);
    let ly = clamp(i32(gy) - i32(params.origin_y), 0, i32(textureDimensions(t_src).y) - 1);
    return textureLoad(t_src, vec2<i32>(lx, ly), 0);
}

@compute @workgroup_size(8, 8)
fn cs_main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if gid.x >= params.width || gid.y >= params.height {
        return;
    }
    let bs = max(params.block_size, 2u);
    let gx = gid.x + params.start_x + params.origin_x;
    let gy = gid.y + params.start_y + params.origin_y;
    let bx = (gx / bs) * bs;
    let by = (gy / bs) * bs;

    // Average a 2x2 sample near the tile center for stable colors without aliasing.
    let c0 = load_global(bx + bs / 2u, by + bs / 2u);
    let c1 = load_global(bx + bs / 4u, by + bs / 2u);
    let c2 = load_global(bx + bs / 2u, by + bs / 4u);
    let c3 = load_global(bx + bs / 4u, by + bs / 4u);

    let avg = (c0 + c1 + c2 + c3) * 0.25;
    textureStore(t_dst, vec2<i32>(i32(gid.x), i32(gid.y)), avg);
}
