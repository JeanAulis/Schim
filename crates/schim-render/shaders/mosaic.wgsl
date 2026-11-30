struct MosaicParams {
    width: u32,
    height: u32,
    block_size: u32,
    _pad: u32,
};

@group(0) @binding(0) var t_src: texture_2d<f32>;
@group(0) @binding(1) var t_dst: texture_storage_2d<rgba8unorm, write>;
@group(0) @binding(2) var<uniform> params: MosaicParams;

@compute @workgroup_size(8, 8)
fn cs_main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if gid.x >= params.width || gid.y >= params.height {
        return;
    }
    let bs = max(params.block_size, 2u);
    let bx = (gid.x / bs) * bs;
    let by = (gid.y / bs) * bs;

    // Average a 2x2 sample near the tile center for stable colors without aliasing.
    let cx0 = min(bx + bs / 2u, params.width - 1u);
    let cy0 = min(by + bs / 2u, params.height - 1u);
    let cx1 = min(bx + bs / 4u, params.width - 1u);
    let cy1 = min(by + bs / 4u, params.height - 1u);

    let c0 = textureLoad(t_src, vec2<i32>(i32(cx0), i32(cy0)), 0);
    let c1 = textureLoad(t_src, vec2<i32>(i32(cx1), i32(cy0)), 0);
    let c2 = textureLoad(t_src, vec2<i32>(i32(cx0), i32(cy1)), 0);
    let c3 = textureLoad(t_src, vec2<i32>(i32(cx1), i32(cy1)), 0);

    let avg = (c0 + c1 + c2 + c3) * 0.25;
    textureStore(t_dst, vec2<i32>(i32(gid.x), i32(gid.y)), avg);
}
