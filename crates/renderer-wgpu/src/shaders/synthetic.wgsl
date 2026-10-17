struct CameraUniform {
  world_center: vec2<f32>,
  viewport_size: vec2<f32>,
  viewport_origin: vec2<f32>,
  window_size: vec2<f32>,
  zoom: f32,
  dpi_scale: f32,
  inspection: vec2<f32>,
  photo_color: vec4<f32>,
  selection_color: vec4<f32>,
};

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
  @location(7) @interpolate(flat) uv_rect: vec4<f32>,
  @location(8) @interpolate(flat) image_rect: vec4<f32>,
  @location(9) @interpolate(flat) world_rotation: vec2<f32>,
};

@group(0) @binding(0)
var<uniform> camera: CameraUniform;

@group(1) @binding(0)
var atlas_texture: texture_2d_array<f32>;

@group(1) @binding(1)
var atlas_sampler: sampler;

@group(1) @binding(2)
var detail_texture: texture_2d<f32>;

@group(2) @binding(0)
var board_text_texture: texture_2d_array<f32>;

@group(2) @binding(1)
var board_text_sampler: sampler;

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
fn vs_main(input: VertexInput, @builtin(vertex_index) vertex_index: u32) -> VertexOutput {
  let corners = array<vec2<f32>, 6>(
    vec2<f32>(0.0, 0.0),
    vec2<f32>(1.0, 0.0),
    vec2<f32>(0.0, 1.0),
    vec2<f32>(0.0, 1.0),
    vec2<f32>(1.0, 0.0),
    vec2<f32>(1.0, 1.0),
  );

  if (input.texture_info.y & 1024u) != 0u {
    let start = camera.viewport_origin + camera.viewport_size * camera.dpi_scale * 0.5
      + (input.rect.xy - camera.world_center) * camera.zoom * camera.dpi_scale;
    let size = max(input.rect.zw * camera.zoom * camera.dpi_scale, vec2<f32>(camera.dpi_scale));
    let point = start - vec2<f32>(camera.dpi_scale)
      + corners[vertex_index] * (size + vec2<f32>(2.0 * camera.dpi_scale));
    var output: VertexOutput;
    output.position = vec4<f32>(point.x / camera.window_size.x * 2.0 - 1.0,
      1.0 - point.y / camera.window_size.y * 2.0, 0.0, 1.0);
    output.flags = input.texture_info.y;
    output.image_rect = vec4<f32>(start, size);
    return output;
  }

  if (input.texture_info.y & 128u) != 0u {
    let corner = corners[vertex_index];
    let physical_size = camera.viewport_size * camera.dpi_scale;
    let center = camera.viewport_origin + physical_size * 0.5
      + (input.rect.xy - camera.world_center) * camera.zoom * camera.dpi_scale;
    let point = center + (corner * 2.0 - vec2<f32>(1.0)) * input.rect.z * camera.dpi_scale;
    var output: VertexOutput;
    output.position = vec4<f32>(point.x / camera.window_size.x * 2.0 - 1.0, 1.0 - point.y / camera.window_size.y * 2.0, 0.0, 1.0);
    output.local_uv = corner;
    output.flags = input.texture_info.y;
    output.uv_rect = vec4<f32>(input.rect.z * camera.dpi_scale, 0.0, 0.0, 0.0);
    output.color = input.color;
    // Singletons that are already legible as detailed images need no overview dot.
    if input.texture_info.x == 1u && (input.texture_info.y & 256u) == 0u && input.geometry_info.x * camera.zoom >= 8.0 {
      output.color.a = 0.0;
    }
    return output;
  }

  let crop_editing = (input.texture_info.y & 16u) != 0u;
  let selected = (input.texture_info.y & 2u) != 0u;
  // Reserve screen space outside the image for a 2 CSS px ring and active marker.
  // Texture coordinates still describe the original, unmodified image rectangle.
  let outset = select(0.0, 5.0, selected && !crop_editing);
  let corner = corners[vertex_index]
    + (corners[vertex_index] * 2.0 - vec2<f32>(1.0))
      * outset / max(input.rect.zw * camera.zoom, vec2<f32>(0.000001));
  let centered = (corner - vec2<f32>(0.5)) * input.rect.zw;
  let world_position = input.rect.xy + input.rect.zw * 0.5 + vec2<f32>(
    centered.x * input.geometry_info.z - centered.y * input.geometry_info.w,
    centered.x * input.geometry_info.w + centered.y * input.geometry_info.z);
  let physical_viewport_size = camera.viewport_size * camera.dpi_scale;
  let local_position =
    (world_position - camera.world_center) * camera.zoom * camera.dpi_scale
    + physical_viewport_size * 0.5;
  let screen_position = camera.viewport_origin + local_position;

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
  output.uv_rect = input.uv_rect;
  output.world_rotation = input.geometry_info.zw;
  output.image_rect = vec4<f32>(
    camera.viewport_origin + (input.rect.xy - camera.world_center) * camera.zoom * camera.dpi_scale
      + physical_viewport_size * 0.5,
    input.rect.zw * camera.zoom * camera.dpi_scale,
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

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
  if (input.flags & 8192u) != 0u {
    // Straight-alpha sRGB text has its own namespace; photo adjustments never apply.
    return textureSampleLevel(board_text_texture, board_text_sampler, input.uv, i32(input.texture_layer), 0.0);
  }
  if (input.flags & 1024u) != 0u {
    let edge = min(input.position.xy - input.image_rect.xy,
      input.image_rect.xy + input.image_rect.zw - input.position.xy) / camera.dpi_scale;
    let distance = min(edge.x, edge.y);
    if distance < -0.5 { discard; }
    let line = min(input.image_rect.z, input.image_rect.w) <= camera.dpi_scale;
    return vec4<f32>(camera.selection_color.rgb, select(0.10, 1.0, line || distance < 0.5));
  }
  if (input.flags & 128u) != 0u {
    if (input.flags & 512u) != 0u {
      let edge = min(input.local_uv, vec2<f32>(1.0) - input.local_uv) * 2.0 * input.uv_rect.x;
      let border = min(edge.x, edge.y) < camera.dpi_scale;
      return select(camera.selection_color, vec4<f32>(0.055, 0.055, 0.055, 1.0), border);
    }
    let distance = length(input.local_uv * 2.0 - vec2<f32>(1.0));
    let opacity = 1.0 - smoothstep(1.0 - 1.0 / max(input.uv_rect.x, 1.0), 1.0, distance);
    return vec4<f32>(input.color.rgb, input.color.a * opacity);
  }
  let has_texture = (input.flags & 1u) != 0u;
  let has_detail = (input.flags & 64u) != 0u;
  let selected = (input.flags & 2u) != 0u;
  let is_active = (input.flags & 32u) != 0u;
  let crop_editing = (input.flags & 16u) != 0u;
  var image_position = input.position.xy;
  if input.world_rotation.x != 1.0 || input.world_rotation.y != 0.0 {
    let center = input.image_rect.xy + input.image_rect.zw * 0.5;
    let delta = input.position.xy - center;
    image_position = center + vec2<f32>(
      delta.x * input.world_rotation.x + delta.y * input.world_rotation.y,
      -delta.x * input.world_rotation.y + delta.y * input.world_rotation.x);
  }
  let edge_css = min(image_position - input.image_rect.xy,
    input.image_rect.xy + input.image_rect.zw - image_position) / camera.dpi_scale;
  if selected && !crop_editing && min(edge_css.x, edge_css.y) < 0.0 {
    let outside_css = -min(edge_css.x, edge_css.y);
    let ring = outside_css >= 1.0 && outside_css < 3.0;
    let marker_half_width = min(10.0, input.image_rect.z * 0.25 / camera.dpi_scale);
    let active_marker = is_active && input.local_uv.y > 1.0
      && -edge_css.y >= 3.0 && -edge_css.y < 5.0
      && abs(image_position.x - input.image_rect.x - input.image_rect.z * 0.5) / camera.dpi_scale < marker_half_width;
    if ring || active_marker {
      return camera.selection_color;
    }
    discard;
  }
  if (input.flags & (2048u | 4096u)) != 0u {
    // Real document surfaces use their canonical rectangle and rotation, without photo edits.
    if min(edge_css.x, edge_css.y) < 0.0 { discard; }
    if min(edge_css.x, edge_css.y) < 1.0 { return input.uv_rect; }
    if (input.flags & 4096u) != 0u { discard; }
    return input.color;
  }
  let valid_source = source_uv_is_valid(input.source_uv);
  let texture_extent = select(vec2<f32>(textureDimensions(atlas_texture)), vec2<f32>(textureDimensions(detail_texture)), has_detail);
  let pixel_position = input.source_uv * input.uv_rect.zw * texture_extent;
  let pixel_derivative = max(fwidth(pixel_position), vec2<f32>(0.000001));
  let grid_visible = camera.inspection.x > 0.5 && is_active && !crop_editing
    && valid_source && (has_texture || has_detail) && max(pixel_derivative.x, pixel_derivative.y) <= 0.125;

  var color = input.color;
  if has_detail && valid_source {
    color = textureSample(
      detail_texture,
      atlas_sampler,
      input.uv,
    );
  } else if has_texture && valid_source {
    color = textureSample(
      atlas_texture,
      atlas_sampler,
      input.uv,
      i32(input.texture_layer),
    );
  } else if !valid_source {
    color = vec4<f32>(0.025, 0.025, 0.023, 1.0);
  }

  if grid_visible {
    // Sample the pixel center so magnification and its grid describe the same texel.
    let sample_uv = input.uv_rect.xy + (floor(pixel_position) + vec2<f32>(0.5)) / texture_extent;
    if has_detail {
      color = textureSampleLevel(detail_texture, atlas_sampler, sample_uv, 0.0);
    } else {
      color = textureSampleLevel(atlas_texture, atlas_sampler, sample_uv, i32(input.texture_layer), 0.0);
    }
    let cell_edge = min(fract(pixel_position), vec2<f32>(1.0) - fract(pixel_position)) / pixel_derivative;
    if min(cell_edge.x, cell_edge.y) < 0.6 {
      color = vec4<f32>(mix(color.rgb, vec3<f32>(0.06), 0.45), color.a);
    }
  }

  if is_active && valid_source && camera.photo_color.w > 0.5 {
    let exposed = max((color.rgb * camera.photo_color.x - vec3<f32>(0.18)) * camera.photo_color.y + vec3<f32>(0.18), vec3<f32>(0.0));
    let luma = dot(exposed, vec3<f32>(0.2126, 0.7152, 0.0722));
    color = vec4<f32>(clamp(vec3<f32>(luma) + (exposed - vec3<f32>(luma)) * camera.photo_color.z, vec3<f32>(0.0), vec3<f32>(1.0)), color.a);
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
      return camera.selection_color;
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
  }
  // A resident texture replaces the placeholder color above, but still uses its presentation opacity.
  if has_texture || has_detail {
    color.a *= input.color.a;
  }
  return color;
}

@vertex
fn vs_checker(@builtin(vertex_index) vertex_index: u32) -> @builtin(position) vec4<f32> {
  var positions = array<vec2<f32>, 3>(
    vec2<f32>(-1.0, -1.0),
    vec2<f32>(3.0, -1.0),
    vec2<f32>(-1.0, 3.0),
  );
  return vec4<f32>(positions[vertex_index], 0.0, 1.0);
}

@fragment
fn fs_checker(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
  let cell = 16.0;
  let checker = (i32(floor(position.x / cell)) + i32(floor(position.y / cell))) & 1;
  let light = vec3<f32>(0.72, 0.72, 0.70);
  let dark = vec3<f32>(0.42, 0.42, 0.40);
  let rgb = select(light, dark, checker == 1);
  return vec4<f32>(rgb, 1.0);
}
