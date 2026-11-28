struct CameraUniform {
  world_center: vec2<f32>,
  viewport_size: vec2<f32>,
  viewport_origin: vec2<f32>,
  window_size: vec2<f32>,
  zoom: f32,
  dpi_scale: f32,
  // x: drop-shadow opacity, y: corner radius in logical pixels.
  surface_style: vec2<f32>,
  time_seconds: f32,
  // Exponential rate (1/s) of the preview fade-in; 0 shows previews at once.
  reveal_rate: f32,
  _padding: vec2<f32>,
  // Hovered instance index and start time, then the tile settling back; -1 = none.
  hover: vec4<f32>,
  // x: settling tile's level when left, y: rise rate, z: fall rate, w: lift (logical px).
  hover_motion: vec4<f32>,
};

// Below this on-screen size a tile does not lift: the motion would be noise.
const HOVER_FULL_LIFT_SIDE_PX: f32 = 48.0;
const HOVER_SHADOW_GAIN: f32 = 0.7;

fn hover_level(instance: f32) -> f32 {
  if instance == camera.hover.x {
    return 1.0 - exp(-camera.hover_motion.y * max(camera.time_seconds - camera.hover.y, 0.0));
  }
  if instance == camera.hover.z {
    return camera.hover_motion.x * exp(-camera.hover_motion.z * max(camera.time_seconds - camera.hover.w, 0.0));
  }
  return 0.0;
}

// Logical pixels. Both shrink with the tile so dense, zoomed-out grids stay
// crisp and shadows never reach a neighbour.
const SHADOW_BLUR_PX: f32 = 14.0;
const SHADOW_BLUR_TILE_FRACTION: f32 = 0.07;
const CORNER_RADIUS_TILE_FRACTION: f32 = 0.06;
const SHADOW_DROP: f32 = 0.35;

struct VertexInput {
  @location(0) rect: vec4<f32>,
  @location(1) color: vec4<f32>,
  @location(2) uv_rect: vec4<f32>,
  @location(3) texture_info: vec2<u32>,
  @location(4) crop_rect: vec4<f32>,
  @location(5) geometry_info: vec4<f32>,
};

struct VertexOutput {
  @builtin(position) position: vec4<f32>,
  @location(0) color: vec4<f32>,
  @location(1) uv: vec2<f32>,
  @location(2) local_uv: vec2<f32>,
  @location(3) source_uv: vec2<f32>,
  @location(4) crop_rect: vec4<f32>,
  @location(5) @interpolate(flat) texture_layer: u32,
  @location(6) @interpolate(flat) flags: u32,
  @location(7) @interpolate(flat) rect_px: vec2<f32>,
  // x: shadow blur, y: corner radius, both in physical pixels.
  @location(8) @interpolate(flat) surface_px: vec2<f32>,
  @location(9) @interpolate(flat) reveal: f32,
  // x: hover level 0..1, y: lift in physical pixels.
  @location(10) @interpolate(flat) hover: vec2<f32>,
};

@group(0) @binding(0)
var<uniform> camera: CameraUniform;

@group(1) @binding(0)
var atlas_texture: texture_2d_array<f32>;

@group(1) @binding(1)
var atlas_sampler: sampler;

fn inverse_straighten(
  point: vec2<f32>,
  radians: f32,
  oriented_aspect: f32,
) -> vec2<f32> {
  let centered = point - vec2<f32>(0.5, 0.5);
  let pixel_space = vec2<f32>(centered.x * oriented_aspect, centered.y);
  let angle = -radians;
  let cosine = cos(angle);
  let sine = sin(angle);
  let rotated = vec2<f32>(
    cosine * pixel_space.x - sine * pixel_space.y,
    sine * pixel_space.x + cosine * pixel_space.y,
  );
  return vec2<f32>(rotated.x / oriented_aspect, rotated.y) + vec2<f32>(0.5, 0.5);
}

fn inverse_quarter_turn(point: vec2<f32>, quarter_turns: u32) -> vec2<f32> {
  switch quarter_turns {
    case 1u: { return vec2<f32>(point.y, 1.0 - point.x); }
    case 2u: { return vec2<f32>(1.0 - point.x, 1.0 - point.y); }
    case 3u: { return vec2<f32>(1.0 - point.y, point.x); }
    default: { return point; }
  }
}

@vertex
fn vs_main(
  input: VertexInput,
  @builtin(vertex_index) vertex_index: u32,
  @builtin(instance_index) instance_index: u32,
) -> VertexOutput {
  let corners = array<vec2<f32>, 6>(
    vec2<f32>(0.0, 0.0),
    vec2<f32>(1.0, 0.0),
    vec2<f32>(0.0, 1.0),
    vec2<f32>(0.0, 1.0),
    vec2<f32>(1.0, 0.0),
    vec2<f32>(1.0, 1.0),
  );

  let crop_editing = (input.texture_info.y & 16u) != 0u;
  let rect_px = max(input.rect.zw * camera.zoom * camera.dpi_scale, vec2<f32>(0.001, 0.001));
  let min_side = min(rect_px.x, rect_px.y);
  let shadow_px = select(
    min(SHADOW_BLUR_PX * camera.dpi_scale, min_side * SHADOW_BLUR_TILE_FRACTION),
    0.0,
    crop_editing || camera.surface_style.x <= 0.0,
  );
  let radius_px = select(
    min(camera.surface_style.y * camera.dpi_scale, min_side * CORNER_RADIUS_TILE_FRACTION),
    0.0,
    crop_editing,
  );
  let hover = select(hover_level(f32(instance_index)), 0.0, crop_editing);
  let lift_px = camera.hover_motion.w * camera.dpi_scale * hover
    * clamp(min_side / (HOVER_FULL_LIFT_SIDE_PX * camera.dpi_scale), 0.0, 1.0);
  // Grow the quad so the shadow has room; every downstream mapping is affine,
  // so corners outside [0, 1] extrapolate exactly.
  let expansion = (shadow_px * (1.5 + SHADOW_DROP) + lift_px * 2.0) / rect_px;
  let corner = corners[vertex_index] * (vec2<f32>(1.0, 1.0) + expansion * 2.0) - expansion;
  let world_position = input.rect.xy + corner * input.rect.zw;
  let physical_viewport_size = camera.viewport_size * camera.dpi_scale;
  let local_position =
    (world_position - camera.world_center) * camera.zoom * camera.dpi_scale
    + physical_viewport_size * 0.5;
  let screen_position = camera.viewport_origin + local_position - vec2<f32>(0.0, lift_px);

  let ndc = vec2<f32>(
    (screen_position.x / camera.window_size.x) * 2.0 - 1.0,
    1.0 - (screen_position.y / camera.window_size.y) * 2.0,
  );

  let display_corner = select(
    input.crop_rect.xy + corner * input.crop_rect.zw,
    corner,
    crop_editing,
  );
  let straightened_corner = inverse_straighten(
    display_corner,
    input.geometry_info.x,
    max(input.geometry_info.y, 0.0001),
  );
  let quarter_turns = (input.texture_info.y >> 2u) & 3u;
  let texture_corner = inverse_quarter_turn(straightened_corner, quarter_turns);

  var output: VertexOutput;
  output.position = vec4<f32>(ndc, 0.0, 1.0);
  output.color = input.color;
  output.uv = input.uv_rect.xy + texture_corner * input.uv_rect.zw;
  output.local_uv = corner;
  output.source_uv = texture_corner;
  output.crop_rect = input.crop_rect;
  output.texture_layer = input.texture_info.x;
  output.flags = input.texture_info.y;
  output.rect_px = rect_px;
  output.surface_px = vec2<f32>(shadow_px, radius_px);
  output.hover = vec2<f32>(hover, lift_px);
  let reveal_elapsed = max(camera.time_seconds - input.geometry_info.z, 0.0);
  output.reveal = select(
    1.0,
    clamp(1.0 - exp(-camera.reveal_rate * reveal_elapsed), 0.0, 1.0),
    camera.reveal_rate > 0.0 && reveal_elapsed < 60.0,
  );
  return output;
}

fn source_uv_is_valid(source_uv: vec2<f32>) -> bool {
  return all(source_uv >= vec2<f32>(0.0, 0.0))
    && all(source_uv <= vec2<f32>(1.0, 1.0));
}

fn point_inside_rect(point: vec2<f32>, rect: vec4<f32>) -> bool {
  return point.x >= rect.x
    && point.x <= rect.x + rect.z
    && point.y >= rect.y
    && point.y <= rect.y + rect.w;
}

fn crop_handle_distance(
  point: vec2<f32>,
  handle: vec2<f32>,
  pixel_uv: vec2<f32>,
) -> f32 {
  return length((point - handle) / max(pixel_uv, vec2<f32>(0.000001, 0.000001)));
}

// Signed distance in pixels to a rounded rectangle centred on the origin.
fn rounded_rect_distance(point: vec2<f32>, half_size: vec2<f32>, radius: f32) -> f32 {
  let q = abs(point) - half_size + vec2<f32>(radius, radius);
  return length(max(q, vec2<f32>(0.0, 0.0))) + min(max(q.x, q.y), 0.0) - radius;
}

// Straight-alpha composite of a tile over its own drop shadow.
fn composite_surface(color: vec4<f32>, coverage: f32, shadow: f32) -> vec4<f32> {
  let surface_alpha = color.a * coverage;
  let alpha = surface_alpha + shadow * (1.0 - surface_alpha);
  if alpha <= 0.0001 {
    return vec4<f32>(0.0, 0.0, 0.0, 0.0);
  }
  return vec4<f32>(color.rgb * (surface_alpha / alpha), alpha);
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
  let has_texture = (input.flags & 1u) != 0u;
  let selected = (input.flags & 2u) != 0u;
  let is_active = (input.flags & 32u) != 0u;
  let crop_editing = (input.flags & 16u) != 0u;
  let valid_source = source_uv_is_valid(input.source_uv);

  // Sampled in uniform control flow: the mip level comes from screen-space
  // derivatives, which are undefined inside a divergent branch.
  let preview = textureSample(
    atlas_texture,
    atlas_sampler,
    input.uv,
    i32(input.texture_layer),
  );
  var color = input.color;
  if has_texture && valid_source {
    color = mix(input.color, preview, input.reveal);
  } else if !valid_source {
    color = vec4<f32>(0.025, 0.025, 0.023, 1.0);
  }

  if crop_editing {
    let crop = input.crop_rect;
    let inside_crop = point_inside_rect(input.local_uv, crop);
    let pixel_uv = max(fwidth(input.local_uv), vec2<f32>(0.000001, 0.000001));
    let line_width = max(pixel_uv.x, pixel_uv.y) * 1.25;
    let left = crop.x;
    let right = crop.x + crop.z;
    let top = crop.y;
    let bottom = crop.y + crop.w;
    let center_x = left + crop.z * 0.5;
    let center_y = top + crop.w * 0.5;
    let handles = array<vec2<f32>, 8>(
      vec2<f32>(left, top),
      vec2<f32>(center_x, top),
      vec2<f32>(right, top),
      vec2<f32>(right, center_y),
      vec2<f32>(right, bottom),
      vec2<f32>(center_x, bottom),
      vec2<f32>(left, bottom),
      vec2<f32>(left, center_y),
    );

    var nearest_handle = 1e9;
    for (var index = 0u; index < 8u; index += 1u) {
      nearest_handle = min(
        nearest_handle,
        crop_handle_distance(input.local_uv, handles[index], pixel_uv),
      );
    }

    let within_horizontal_span = input.local_uv.x >= left - line_width
      && input.local_uv.x <= right + line_width;
    let within_vertical_span = input.local_uv.y >= top - line_width
      && input.local_uv.y <= bottom + line_width;
    let crop_border =
      (within_horizontal_span
        && min(abs(input.local_uv.y - top), abs(input.local_uv.y - bottom)) <= line_width)
      || (within_vertical_span
        && min(abs(input.local_uv.x - left), abs(input.local_uv.x - right)) <= line_width);

    if nearest_handle <= 5.0 {
      return vec4<f32>(0.91, 0.85, 0.47, 1.0);
    }
    if crop_border {
      return vec4<f32>(0.96, 0.96, 0.93, 1.0);
    }

    if inside_crop {
      let third_x_1 = left + crop.z / 3.0;
      let third_x_2 = left + crop.z * 2.0 / 3.0;
      let third_y_1 = top + crop.w / 3.0;
      let third_y_2 = top + crop.w * 2.0 / 3.0;
      let on_guide = min(
        min(abs(input.local_uv.x - third_x_1), abs(input.local_uv.x - third_x_2)),
        min(abs(input.local_uv.y - third_y_1), abs(input.local_uv.y - third_y_2)),
      ) <= line_width * 0.65;
      if on_guide {
        color = mix(color, vec4<f32>(1.0, 1.0, 1.0, color.a), 0.48);
      }
    } else {
      color = vec4<f32>(color.rgb * 0.28, color.a);
    }
    return color;
  }

  let pixel = (input.local_uv - vec2<f32>(0.5, 0.5)) * input.rect_px;
  let half_size = input.rect_px * 0.5;
  let radius = input.surface_px.y;
  let distance = rounded_rect_distance(pixel, half_size, radius);
  let coverage = clamp(0.5 - distance, 0.0, 1.0);

  if selected {
    let ring_px = select(1.5, 3.5, is_active) * camera.dpi_scale;
    let ring = clamp(distance + ring_px + 0.5, 0.0, 1.0);
    color = mix(color, vec4<f32>(0.91, 0.85, 0.47, 1.0), ring);
  }

  var shadow = 0.0;
  let blur = input.surface_px.x;
  if blur > 0.0 {
    // A lifted tile casts a lower, softer and denser shadow; the shadow stays
    // roughly in place while the tile rises above it.
    let lift = input.hover.x;
    let spread = blur * (1.0 + 0.4 * lift);
    let drop = vec2<f32>(0.0, blur * SHADOW_DROP + input.hover.y * 1.5);
    let shadow_distance = rounded_rect_distance(pixel - drop, half_size, radius);
    let elevation = select(1.0, 1.6, is_active) * (1.0 + HOVER_SHADOW_GAIN * lift);
    shadow = camera.surface_style.x * elevation
      * (1.0 - smoothstep(-spread * 0.5, spread, shadow_distance));
  }
  return composite_surface(color, coverage, min(shadow, 1.0));
}
