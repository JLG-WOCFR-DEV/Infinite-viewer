// HDR calibration pattern for the v2 viewport layer (ported from the phase 0 surface spike).
//
// Every colour is computed in *linear, extended BT.709* (scRGB semantics: 1.0 = SDR reference
// white, negative components = colours outside the sRGB gamut) and only encoded for the surface
// colour space at the very end.
//
// Bands, top to bottom:
//   0.00-0.22  luminance ramp 0 -> ramp_max, ticks at 1.0 (white) and at the live headroom (red)
//   0.22-0.34  stepped patches 0.5 1 1.5 2 3 4 6 8 12 16
//   0.34-0.52  Display-P3 primaries: left half = P3 colour, right half = same colour clipped to sRGB
//   0.52-0.70  Rec.2020 primaries, same split
//   0.70-0.94  banding: 0..0.08 linear ramp, top half quantised to 8-bit sRGB, bottom half f16
//   0.94-1.00  animated sweep bar (flicker probe) + frame parity
// A 2 px magenta border marks the exact layer edge (resize-mismatch probe).

struct Uniforms {
    size: vec2<f32>,
    headroom: f32,
    ramp_max: f32,
    // 0 = ExtendedSrgbLinear, 1 = ExtendedSrgb (encoded), 2 = ExtendedDisplayP3 (encoded),
    // 3 = Bt2100Pq, 4 = Srgb (SDR fallback, clipped), 5 = DisplayP3 (SDR, clipped)
    mode: u32,
    frame: u32,
    time: f32,
    animate: u32,
};

@group(0) @binding(0) var<uniform> u: Uniforms;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> VsOut {
    // Fullscreen triangle.
    let uv = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    var out: VsOut;
    out.pos = vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0);
    return out;
}

// Linear Display-P3 -> linear BT.709.
const P3_TO_709 = mat3x3<f32>(
    vec3<f32>(1.2249401, -0.0420569, -0.0196376),
    vec3<f32>(-0.2249404, 1.0420571, -0.0786361),
    vec3<f32>(0.0000001, 0.0000000, 1.0982735),
);
// Linear BT.2020 -> linear BT.709.
const BT2020_TO_709 = mat3x3<f32>(
    vec3<f32>(1.6604910, -0.1245505, -0.0181508),
    vec3<f32>(-0.5876411, 1.1328999, -0.1005789),
    vec3<f32>(-0.0728499, -0.0083494, 1.1187297),
);
// Linear BT.709 -> linear BT.2020 / Display-P3 (for encoding).
const BT709_TO_2020 = mat3x3<f32>(
    vec3<f32>(0.6274040, 0.0690970, 0.0163916),
    vec3<f32>(0.3292820, 0.9195400, 0.0880132),
    vec3<f32>(0.0433136, 0.0113612, 0.8955950),
);
const BT709_TO_P3 = mat3x3<f32>(
    vec3<f32>(0.8224621, 0.0331941, 0.0170827),
    vec3<f32>(0.1775380, 0.9668058, 0.0723974),
    vec3<f32>(0.0000000, 0.0000000, 0.9105199),
);

fn srgb_oetf(x: f32) -> f32 {
    // Sign-preserving, extended past 1.0 (IEC 61966-2-2 style).
    let a = abs(x);
    var e: f32;
    if a <= 0.0031308 {
        e = a * 12.92;
    } else {
        e = 1.055 * pow(a, 1.0 / 2.4) - 0.055;
    }
    return sign(x) * e;
}

fn srgb_eotf(x: f32) -> f32 {
    let a = abs(x);
    var l: f32;
    if a <= 0.04045 {
        l = a / 12.92;
    } else {
        l = pow((a + 0.055) / 1.055, 2.4);
    }
    return sign(x) * l;
}

fn pq_oetf(nits: f32) -> f32 {
    let m1 = 0.1593017578125;
    let m2 = 78.84375;
    let c1 = 0.8359375;
    let c2 = 18.8515625;
    let c3 = 18.6875;
    let y = pow(clamp(nits / 10000.0, 0.0, 1.0), m1);
    return pow((c1 + c2 * y) / (1.0 + c3 * y), m2);
}

fn encode(lin709: vec3<f32>) -> vec3<f32> {
    switch u.mode {
        case 0u: {
            return lin709;
        }
        case 1u: {
            return vec3<f32>(srgb_oetf(lin709.r), srgb_oetf(lin709.g), srgb_oetf(lin709.b));
        }
        case 2u: {
            let p3 = BT709_TO_P3 * lin709;
            return vec3<f32>(srgb_oetf(p3.r), srgb_oetf(p3.g), srgb_oetf(p3.b));
        }
        case 3u: {
            // BT.2408: SDR reference white sits at 203 nits.
            let c = max(BT709_TO_2020 * lin709, vec3<f32>(0.0)) * 203.0;
            return vec3<f32>(pq_oetf(c.r), pq_oetf(c.g), pq_oetf(c.b));
        }
        case 5u: {
            let p3 = clamp(BT709_TO_P3 * lin709, vec3<f32>(0.0), vec3<f32>(1.0));
            return vec3<f32>(srgb_oetf(p3.r), srgb_oetf(p3.g), srgb_oetf(p3.b));
        }
        default: {
            let c = clamp(lin709, vec3<f32>(0.0), vec3<f32>(1.0));
            return vec3<f32>(srgb_oetf(c.r), srgb_oetf(c.g), srgb_oetf(c.b));
        }
    }
}

fn clip_to_709(c: vec3<f32>) -> vec3<f32> {
    return clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
}

fn quantise_8bit(lin: f32) -> f32 {
    return srgb_eotf(floor(srgb_oetf(lin) * 255.0 + 0.5) / 255.0);
}

fn pattern(px: vec2<f32>) -> vec3<f32> {
    let uv = px / u.size;
    let border = 2.0;
    if px.x < border || px.y < border || px.x > u.size.x - border || px.y > u.size.y - border {
        return vec3<f32>(1.0, 0.0, 1.0);
    }

    if uv.y < 0.22 {
        let v = uv.x * u.ramp_max;
        let px_per_unit = u.size.x / u.ramp_max;
        if abs(v - 1.0) * px_per_unit < 1.0 {
            return vec3<f32>(0.0);
        }
        if abs(v - u.headroom) * px_per_unit < 1.0 && uv.y > 0.11 {
            return vec3<f32>(1.0, 0.0, 0.0);
        }
        return vec3<f32>(v);
    }

    if uv.y < 0.34 {
        var steps = array<f32, 10>(0.5, 1.0, 1.5, 2.0, 3.0, 4.0, 6.0, 8.0, 12.0, 16.0);
        let i = min(u32(uv.x * 10.0), 9u);
        let cell = fract(uv.x * 10.0);
        if cell < 0.04 || cell > 0.96 {
            return vec3<f32>(0.0);
        }
        return vec3<f32>(steps[i]);
    }

    if uv.y < 0.70 {
        let wide = uv.y < 0.52;
        let i = min(u32(uv.x * 3.0), 2u);
        let cell = fract(uv.x * 3.0);
        if cell < 0.03 || cell > 0.97 {
            return vec3<f32>(0.0);
        }
        var primary = vec3<f32>(0.0);
        primary[i] = 1.0;
        var c: vec3<f32>;
        if wide {
            c = P3_TO_709 * primary;
        } else {
            c = BT2020_TO_709 * primary;
        }
        if cell > 0.5 {
            c = clip_to_709(c);
        }
        return c;
    }

    if uv.y < 0.94 {
        let lin = uv.x * 0.08;
        let band = (uv.y - 0.70) / 0.24;
        if band < 0.5 {
            return vec3<f32>(quantise_8bit(lin));
        }
        return vec3<f32>(lin);
    }

    // Flicker probe: a 1.0-white bar sweeping across at constant speed on a 0.18 grey track,
    // with a frame-parity square on the left that alternates every presented frame.
    if px.x < 24.0 {
        return vec3<f32>(f32(u.frame & 1u) * 2.0);
    }
    if u.animate == 1u {
        let x = fract(u.time * 0.25) * u.size.x;
        if abs(px.x - x) < 6.0 {
            return vec3<f32>(1.0);
        }
    }
    return vec3<f32>(0.18);
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    return vec4<f32>(encode(pattern(in.pos.xy)), 1.0);
}
