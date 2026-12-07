// The image pass of the v2 viewport: one image fitted in the layer, over a background.
//
// The texture is premultiplied linear Rec.2020 with 1.0 = 203 cd/m², which the display shows as its SDR white.
// Each pixel is compressed towards the display's peak when the image is brighter (BT.2390 EETF on the largest
// Rec.2020 component, so the hue is kept), goes to the output primaries, is composited over the background, and
// is encoded for the surface colour space at the very end.
//
// The peak is measured in Rec.2020, not in the output primaries: a saturated colour outside sRGB has a component
// above 1.0 in extended sRGB without being any brighter, and a wide-gamut display shows it as it is. Bringing
// colours into the display's gamut is not this pass's job; the SDR colour spaces clip.

struct Uniforms {
    // Linear Rec.2020 -> linear output primaries.
    to_output: mat3x3<f32>,
    // The image in target pixels: x, y, width, height.
    rect: vec4<f32>,
    // Linear, in the output primaries.
    background: vec4<f32>,
    // The display's peak over SDR white, at least 1.0.
    headroom: f32,
    // The image's peak over reference white, at least 1.0.
    source_peak: f32,
    // 0 = ExtendedSrgbLinear, 1 = ExtendedSrgb, 2 = ExtendedDisplayP3, 3 = Bt2100Pq, 4 = Srgb, 5 = DisplayP3.
    mode: u32,
    opacity: f32,
    surface: vec4<f32>,
    ring: vec4<f32>,
    // ISO 21496-1 GPU gain map parameters (gm_inv_gamma.w > 0.5 when active).
    gm_to_app: mat3x3<f32>,
    gm_from_app: mat3x3<f32>,
    gm_min: vec4<f32>,
    gm_max: vec4<f32>,
    gm_inv_gamma: vec4<f32>,
    gm_base_offset: vec4<f32>,
    gm_alt_offset: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u: Uniforms;
@group(0) @binding(1) var image: texture_2d<f32>;
@group(0) @binding(2) var image_sampler: sampler;
@group(0) @binding(3) var gain_map: texture_2d<f32>;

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

const REFERENCE_WHITE_NITS = 203.0;

fn srgb_oetf(x: f32) -> f32 {
    // Sign-preserving and extended past 1.0, for the extended colour spaces.
    let a = abs(x);
    var e: f32;
    if a <= 0.0031308 {
        e = a * 12.92;
    } else {
        e = 1.055 * pow(a, 1.0 / 2.4) - 0.055;
    }
    return sign(x) * e;
}

const PQ_M1 = 0.1593017578125;
const PQ_M2 = 78.84375;
const PQ_C1 = 0.8359375;
const PQ_C2 = 18.8515625;
const PQ_C3 = 18.6875;

// Absolute luminance in cd/m2 -> PQ signal.
fn pq_inverse_eotf(nits: f32) -> f32 {
    let y = pow(clamp(nits / 10000.0, 0.0, 1.0), PQ_M1);
    return pow((PQ_C1 + PQ_C2 * y) / (1.0 + PQ_C3 * y), PQ_M2);
}

// PQ signal -> absolute luminance in cd/m2.
fn pq_eotf(signal: f32) -> f32 {
    let p = pow(clamp(signal, 0.0, 1.0), 1.0 / PQ_M2);
    let y = max(p - PQ_C1, 0.0) / (PQ_C2 - PQ_C3 * p);
    return 10000.0 * pow(y, 1.0 / PQ_M1);
}

// BT.2390 EETF from the image's peak to the display's, on a value relative to SDR white. The identity below the
// knee; a value above the image's declared peak lands on the display's peak.
fn compress(value: f32) -> f32 {
    let source_max = pq_inverse_eotf(u.source_peak * REFERENCE_WHITE_NITS);
    let e1 = min(pq_inverse_eotf(value * REFERENCE_WHITE_NITS) / source_max, 1.0);
    let max_lum = pq_inverse_eotf(u.headroom * REFERENCE_WHITE_NITS) / source_max;
    let ks = 1.5 * max_lum - 0.5;
    if e1 < ks {
        return value;
    }
    let t = (e1 - ks) / (1.0 - ks);
    let t2 = t * t;
    let t3 = t2 * t;
    let e2 = (2.0 * t3 - 3.0 * t2 + 1.0) * ks + (t3 - 2.0 * t2 + t) * (1.0 - ks) + (-2.0 * t3 + 3.0 * t2) * max_lum;
    return pq_eotf(e2 * source_max) / REFERENCE_WHITE_NITS;
}

// Evaluates an ISO 21496-1 gain map on the GPU for the current display headroom.
fn apply_gain_map(colour: vec3<f32>, uv: vec2<f32>) -> vec3<f32> {
    if u.gm_inv_gamma.w <= 0.5 {
        return colour;
    }
    let base_h = u.gm_min.w;
    let alt_h = u.gm_max.w;
    let diff = alt_h - base_h;
    if abs(diff) < 1e-6 {
        return colour;
    }
    var weight = clamp((log2(max(u.headroom, 1.0)) - base_h) / diff, 0.0, 1.0);
    if alt_h < base_h {
        weight = -weight;
    }
    if abs(weight) < 1e-6 {
        return colour;
    }
    let encoded = clamp(textureSampleLevel(gain_map, image_sampler, uv, 0.0).rgb, vec3<f32>(0.0), vec3<f32>(1.0));
    let base_app = u.gm_to_app * colour;
    let log_gain = u.gm_min.xyz + (u.gm_max.xyz - u.gm_min.xyz) * pow(encoded, u.gm_inv_gamma.xyz);
    let gained_app = (base_app + u.gm_base_offset.xyz) * exp2(log_gain * weight) - u.gm_alt_offset.xyz;
    return clamp(u.gm_from_app * gained_app, vec3<f32>(-65504.0), vec3<f32>(65504.0));
}

fn to_display(colour: vec3<f32>) -> vec3<f32> {
    let largest = max(colour.r, max(colour.g, colour.b));
    if largest <= 0.0 {
        return colour;
    }
    var mapped = largest;
    // When a gain map is active, it already adapts the image to u.headroom.
    if u.gm_inv_gamma.w <= 0.5 && u.source_peak > u.headroom {
        mapped = compress(largest);
    }
    // Whatever the image declared, nothing leaves the working space above the display's peak.
    mapped = min(mapped, u.headroom);
    return colour * (mapped / largest);
}

// Brings negative out-of-gamut components back into gamut by desaturating towards luminance,
// matching `atlas_color_core::eetf::soft_clip`, then clips to [0, 1].
fn soft_clip(colour: vec3<f32>, luma_weights: vec3<f32>) -> vec3<f32> {
    let y = clamp(dot(colour, luma_weights), 0.0, 1.0);
    let m = min(colour.r, min(colour.g, colour.b));
    var c = colour;
    if m < 0.0 && y > m {
        let t = y / (y - m);
        c = vec3<f32>(y) + (colour - vec3<f32>(y)) * t;
    }
    return clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
}

fn encode(colour: vec3<f32>) -> vec3<f32> {
    switch u.mode {
        case 0u: {
            return colour;
        }
        case 1u, 2u: {
            return vec3<f32>(srgb_oetf(colour.r), srgb_oetf(colour.g), srgb_oetf(colour.b));
        }
        case 3u: {
            let nits = max(colour, vec3<f32>(0.0)) * REFERENCE_WHITE_NITS;
            return vec3<f32>(pq_inverse_eotf(nits.r), pq_inverse_eotf(nits.g), pq_inverse_eotf(nits.b));
        }
        case 5u: {
            // Display P3 D65 luminance weights.
            let c = soft_clip(colour, vec3<f32>(0.22897456, 0.69173852, 0.07928691));
            return vec3<f32>(srgb_oetf(c.r), srgb_oetf(c.g), srgb_oetf(c.b));
        }
        default: {
            // sRGB / Rec.709 D65 luminance weights.
            let c = soft_clip(colour, vec3<f32>(0.21263901, 0.71516868, 0.07219232));
            return vec3<f32>(srgb_oetf(c.r), srgb_oetf(c.g), srgb_oetf(c.b));
        }
    }
}

fn rounded_distance(point: vec2<f32>, half_size: vec2<f32>, radius: f32) -> f32 {
    let q = abs(point) - half_size + radius;
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - radius;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let side = min(u.rect.z, u.rect.w);
    let scale = u.surface.x;
    let hover = u.surface.z;
    // A fitted photo can touch the top of the viewport. Never lift its first row out of view.
    let lift = min(max(u.rect.y, 0.0), min(scale, side / 48.0) * u.surface.w * hover);
    let local = in.pos.xy - u.rect.xy + vec2<f32>(0.0, lift);
    let uv = local / max(u.rect.zw, vec2<f32>(0.0001));
    // Above 200% zoom, snap to texel centres for crisp pixel inspection; below, keep smooth trilinear filtering.
    let tex_size = vec2<f32>(textureDimensions(image, 0));
    let magnified = u.rect.z > tex_size.x * 2.0 && u.rect.w > tex_size.y * 2.0;
    let sample_uv = select(uv, (floor(uv * tex_size) + vec2<f32>(0.5)) / max(tex_size, vec2<f32>(1.0)), magnified);
    // The clamp-to-edge sampler bounds the texels; derivatives must come from the affine UVs.
    let texel = textureSample(image, image_sampler, sample_uv);
    var colour = u.background.rgb;
    var coverage = select(0.0, 1.0, all(uv >= vec2<f32>(0.0)) && all(uv < vec2<f32>(1.0)));
    var ring = 0.0;
    if side <= 0.0 {
        return vec4<f32>(encode(colour), 1.0);
    }
    if scale > 0.0 {
        let half_size = u.rect.zw * 0.5;
        let point = local - half_size;
        let radius = min(6.0 * scale, side * 0.06);
        let distance = rounded_distance(point, half_size, radius);
        coverage = clamp(0.5 - distance, 0.0, 1.0);
        let blur = min(14.0 * scale, side * 0.07);
        let spread = blur * (1.0 + 0.4 * hover);
        let drop = vec2<f32>(0.0, 0.45 * blur + 1.5 * lift);
        let shadow = 1.0 - smoothstep(-0.5 * spread, spread, rounded_distance(point - drop, half_size, radius));
        // Keep the backdrop of transparent image pixels faithful to the theme.
        let outside = 1.0 - coverage;
        colour *= 1.0 - outside * shadow * u.surface.y * (1.0 + 0.7 * hover);
        ring = coverage - clamp(0.5 - distance - u.ring.w, 0.0, 1.0);
    }
    if coverage > 0.0 && texel.a > 0.0 {
        let alpha = min(texel.a, 1.0);
        let gained = apply_gain_map(texel.rgb / alpha, uv);
        let shown = u.to_output * to_display(gained);
        colour += (shown - u.background.rgb) * (alpha * (coverage - ring) * u.opacity);
    }
    colour += (u.ring.rgb - u.background.rgb) * ring;
    return vec4<f32>(encode(colour), 1.0);
}

// Premultiplied display-linear colour. Source peaks keep their own BT.2390 curve.
@fragment
fn fs_layer(in: VsOut) -> @location(0) vec4<f32> {
    let uv = (in.pos.xy - u.rect.xy) / max(u.rect.zw, vec2<f32>(0.0001));
    let texel = textureSample(image, image_sampler, uv);
    let half_size = u.rect.zw * 0.5;
    let point = in.pos.xy - u.rect.xy - half_size;
    let side = min(u.rect.z, u.rect.w);
    let radius = min(6.0 * u.surface.x, side * 0.06);
    let distance = rounded_distance(point, half_size, radius);
    let coverage = clamp(0.5-distance,0.0,1.0);
    let ring = coverage-clamp(0.5-distance-u.ring.w,0.0,1.0);
    if u.source_peak < 0.0 {
        let neutral = mix(u.background.rgb, vec3<f32>(0.18), 0.4);
        return vec4<f32>(neutral * (coverage - ring) + u.ring.rgb * ring, coverage) * u.opacity;
    }
    let a = clamp(texel.a,0.0,1.0);
    let alpha = a*(coverage-ring);
    var colour = u.ring.rgb * ring;
    if alpha > 0.0 { colour += alpha * (u.to_output * to_display(apply_gain_map(texel.rgb / a, uv))); }
    let blur = min(14.0*u.surface.x,side*0.07);
    var shadow = 0.0;
    if blur > 0.0 {
        let d = rounded_distance(point-vec2<f32>(0.0,0.45*blur),half_size,radius);
        shadow = (1.0-coverage)*u.surface.y*(1.0-smoothstep(-0.5*blur,blur,d));
    }
    return vec4<f32>(colour,alpha+ring+shadow)*u.opacity;
}

@fragment
fn fs_output(in: VsOut) -> @location(0) vec4<f32> {
    return vec4<f32>(encode(textureLoad(image,vec2<i32>(in.pos.xy),0).rgb),1.0);
}
