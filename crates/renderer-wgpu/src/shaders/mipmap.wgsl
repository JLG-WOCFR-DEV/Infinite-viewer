// One mip level from the level above: a 2x2 box filter. The source view is
// sRGB, so the average happens in linear light and is re-encoded on write.

@group(0) @binding(0)
var source_level: texture_2d<f32>;

@group(0) @binding(1)
var source_sampler: sampler;

@vertex
fn vs_main(@builtin(vertex_index) vertex_index: u32) -> @builtin(position) vec4<f32> {
  // A single triangle covering the whole target; the scissor limits writes.
  let corner = vec2<f32>(f32((vertex_index << 1u) & 2u), f32(vertex_index & 2u));
  return vec4<f32>(corner * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0), 0.0, 1.0);
}

@fragment
fn fs_main(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
  // Target texel centre (x + 0.5) lands exactly between source texels 2x and
  // 2x + 1, so one bilinear tap averages all four.
  let source_size = vec2<f32>(textureDimensions(source_level));
  return textureSampleLevel(source_level, source_sampler, position.xy * 2.0 / source_size, 0.0);
}
