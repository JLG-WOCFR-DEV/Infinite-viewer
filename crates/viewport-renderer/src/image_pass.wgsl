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
    padding: u32,
};

@group(0) @binding(0) var<uniform> u: Uniforms;
@group(0) @binding(1) var image: texture_2d<f32>;
@group(0) @binding(2) var image_sampler: sampler;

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

fn to_display(colour: vec3<f32>) -> vec3<f32> {
    let largest = max(colour.r, max(colour.g, colour.b));
    if largest <= 0.0 {
        return colour;
    }
    var mapped = largest;
    if u.source_peak > u.headroom {
        mapped = compress(largest);
    }
    // Whatever the image declared, nothing leaves the working space above the display's peak.
    mapped = min(mapped, u.headroom);
    return colour * (mapped / largest);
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
        default: {
            let c = clamp(colour, vec3<f32>(0.0), vec3<f32>(1.0));
            return vec3<f32>(srgb_oetf(c.r), srgb_oetf(c.g), srgb_oetf(c.b));
        }
    }
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let uv = (in.pos.xy - u.rect.xy) / max(u.rect.zw, vec2<f32>(1.0));
    // Sampled before any branch: the mipmap level comes from screen-space derivatives.
    let texel = textureSample(image, image_sampler, clamp(uv, vec2<f32>(0.0), vec2<f32>(1.0)));
    let inside = u.rect.z > 0.0 && u.rect.w > 0.0
        && uv.x >= 0.0 && uv.y >= 0.0 && uv.x < 1.0 && uv.y < 1.0;
    var colour = u.background.rgb;
    if inside && texel.a > 0.0 {
        let alpha = min(texel.a, 1.0);
        let shown = u.to_output * to_display(texel.rgb / alpha);
        colour = shown * alpha + u.background.rgb * (1.0 - alpha);
    }
    return vec4<f32>(encode(colour), 1.0);
}
