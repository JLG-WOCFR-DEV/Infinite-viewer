// One mipmap level from the level above it: each target pixel is the average of the source pixels it covers.
// The texture is premultiplied linear light, so a plain average is right.

@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var source_sampler: sampler;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> VsOut {
    let uv = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    var out: VsOut;
    out.pos = vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0);
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let target_size = max(textureDimensions(source) / 2u, vec2<u32>(1u));
    let uv = in.pos.xy / vec2<f32>(target_size);
    return textureSampleLevel(source, source_sampler, uv, 0.0);
}
