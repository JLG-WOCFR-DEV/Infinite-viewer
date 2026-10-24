// Output transforms from the working space (linear Rec.2020, 1.0 = 203 cd/m²) to a display
// encoding. Mirrors color.rs, written independently.

struct Params {
    // Rows of the 3x3 matrix from Rec.2020 to the output primaries (w unused).
    m0: vec4<f32>,
    m1: vec4<f32>,
    m2: vec4<f32>,
    // Luminance row of the *output* primaries (for soft clipping).
    out_luma: vec4<f32>,
    // x: mode, y: linear scale, z: EETF source peak (PQ signal), w: EETF target peak (PQ signal)
    p0: vec4<f32>,
    // x: tone-map enabled, y: HLG nominal peak nits, z: reference white nits
    p1: vec4<f32>,
};

@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var<uniform> params: Params;

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));
    return vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0);
}

const PQ_M1: f32 = 0.1593017578125;
const PQ_M2: f32 = 78.84375;
const PQ_C1: f32 = 0.8359375;
const PQ_C2: f32 = 18.8515625;
const PQ_C3: f32 = 18.6875;
const LUMA_2020: vec3<f32> = vec3<f32>(0.2627002, 0.6779981, 0.0593017);

fn pq_from_nits(nits: f32) -> f32 {
    let y = pow(clamp(nits / 10000.0, 0.0, 1.0), PQ_M1);
    return pow((PQ_C1 + PQ_C2 * y) / (1.0 + PQ_C3 * y), PQ_M2);
}

fn nits_from_pq(e: f32) -> f32 {
    let p = pow(clamp(e, 0.0, 1.0), 1.0 / PQ_M2);
    return 10000.0 * pow(max(p - PQ_C1, 0.0) / (PQ_C2 - PQ_C3 * p), 1.0 / PQ_M1);
}

fn srgb_oetf(l: f32) -> f32 {
    let a = abs(l);
    var v: f32;
    if (a <= 0.0031308) { v = a * 12.92; } else { v = 1.055 * pow(a, 1.0 / 2.4) - 0.055; }
    return sign(l) * v;
}

fn hlg_oetf(e: f32) -> f32 {
    let a = 0.17883277;
    let b = 1.0 - 4.0 * a;
    let c = 0.5599107295;
    let x = max(e, 0.0);
    if (x <= 1.0 / 12.0) { return sqrt(3.0 * x); }
    return a * log(12.0 * x - b) + c;
}

// BT.2390 EETF on a PQ-domain luminance.
fn eetf(nits: f32) -> f32 {
    let src_max = params.p0.z;
    let max_lum = params.p0.w / src_max;
    let e1 = pq_from_nits(nits) / src_max;
    let ks = 1.5 * max_lum - 0.5;
    var e2 = e1;
    if (e1 >= ks) {
        let t = (e1 - ks) / (1.0 - ks);
        let t2 = t * t;
        let t3 = t2 * t;
        e2 = (2.0 * t3 - 3.0 * t2 + 1.0) * ks + (t3 - 2.0 * t2 + t) * (1.0 - ks) + (-2.0 * t3 + 3.0 * t2) * max_lum;
    }
    return nits_from_pq(clamp(e2 * src_max, 0.0, 1.0));
}

fn to_output(rgb: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(dot(params.m0.xyz, rgb), dot(params.m1.xyz, rgb), dot(params.m2.xyz, rgb));
}

fn soft_clip(rgb: vec3<f32>) -> vec3<f32> {
    let y = clamp(dot(params.out_luma.xyz, rgb), 0.0, 1.0);
    let lo = min(rgb.x, min(rgb.y, rgb.z));
    var c = rgb;
    if (lo < 0.0 && y > lo) {
        c = y + (rgb - y) * (y / (y - lo));
    }
    return clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
}

@fragment
fn fs_main(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let texel = textureLoad(source, vec2<i32>(position.xy), 0);
    let mode = u32(params.p0.x);
    let white = params.p1.z;
    // Optional BT.2390 tone map towards the display peak (SDR, or EDR with limited headroom).
    var rgb = texel.rgb;
    if (params.p1.x > 0.5) {
        let y = max(dot(LUMA_2020, rgb), 0.0) * white;
        if (y > 0.0) { rgb = rgb * (eetf(y) / y); }
    }
    if (mode == 0u) {
        // Extended linear (scRGB / EDR): unclamped, scaled.
        return vec4<f32>(to_output(rgb) * params.p0.y, texel.a);
    }
    if (mode == 1u) {
        let nits = max(to_output(rgb), vec3<f32>(0.0)) * white;
        return vec4<f32>(pq_from_nits(nits.x), pq_from_nits(nits.y), pq_from_nits(nits.z), texel.a);
    }
    if (mode == 2u) {
        let lw = params.p1.y;
        let display = max(rgb, vec3<f32>(0.0)) * white;
        let yd = dot(LUMA_2020, display);
        if (yd <= 0.0) { return vec4<f32>(0.0, 0.0, 0.0, texel.a); }
        let gamma = 1.2 + 0.42 * log2(lw / 1000.0) / log2(10.0);
        let factor = pow(yd / lw, (1.0 - gamma) / gamma) / lw;
        let scene = clamp(display * factor, vec3<f32>(0.0), vec3<f32>(1.0));
        return vec4<f32>(hlg_oetf(scene.x), hlg_oetf(scene.y), hlg_oetf(scene.z), texel.a);
    }
    // mode 3: SDR display: soft-clipped to the output gamut, sRGB encoded.
    let out = soft_clip(to_output(rgb) * params.p0.y);
    return vec4<f32>(srgb_oetf(out.x), srgb_oetf(out.y), srgb_oetf(out.z), texel.a);
}
