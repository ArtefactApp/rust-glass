// Distortion waves, one frame. Ported from Libraries.dev's distortion-waves
// (MIT, (c) Jakub Antalik; its React Native shader, after DistortionWavesKit's
// Metal shaders): each pixel works out the field once, samples the screen
// through the lens with its progressive blur, and lays the colour on top.
// The sparks are shapes drawn after it.
//
// It is drawn like glass over the whole screen, reading the screen captured
// under it and its blurred levels, and owns only the pixels the wave changes.
// The field works in points, the screen is sampled in pixels.

struct Wave {
    // ox oy spine radius | squash time energy swell | w h gravity glow |
    // clear rim tilt ring | hold launched hair_clear -
    f0: vec4f,
    f1: vec4f,
    f2: vec4f,
    f3: vec4f,
    f4: vec4f,
    lens: vec4f,    // on, amplitude, lens width, aberration
    blur: vec4f,    // blur, ahead, behind, near
    band: vec4f,    // lead, tail, strength, light
    rim: vec4f,     // width, softness, corner, unevenness
    hair: vec4f,    // pulse, width, opacity, white
    ahead: vec4f,   // xyz OKLab, w palette count
    behind: vec4f,
    pal: array<vec4f, 9>,
    lumps: array<vec4f, 7>,
};

@group(2) @binding(0) var<uniform> W: Wave;

const COVER: f32 = 60.0;
const PI: f32 = 3.14159265;

fn held_at(p: vec2f) -> f32 {
    if (W.f4.x <= 0.0) {
        return 1.0;
    }
    return smoothstep(W.f4.x * 0.9, W.f4.x * 1.8, length(p - W.f0.xy));
}

struct WField {
    d: f32,
    n: vec2f,
    q: vec2f,
    raw: vec2f,
    g: f32,
};

// The signed distance to the front (d > 0: not reached yet), the way out of
// it (n), the point in the wave's turned frame (q), relative to the origin
// (raw), and how fast the raw distance grows (g).
fn wave_field(p: vec2f) -> WField {
    var o: WField;
    o.raw = p - W.f0.xy;
    let cs = cos(W.f3.z);
    let sn = sin(W.f3.z);
    o.q = vec2f(cs * o.raw.x + sn * o.raw.y, -sn * o.raw.x + cs * o.raw.y);
    let spine = W.f0.z;
    let radius = W.f0.w;
    let squash = W.f1.x;
    let time = W.f1.y;
    let swell = W.f1.w;
    let mx = o.q.x * squash;
    let v = vec2f(max(abs(mx) - spine, 0.0), o.q.y);
    let l = max(length(v), 1e-3);
    let grad = vec2f(v.x * sign(o.q.x) * squash, v.y) / l;
    o.g = max(length(grad), 1e-3);
    var bend: f32;
    if (W.f3.w > 0.5) {
        let a = atan2(o.q.y, o.q.x);
        bend = 0.62 * sin(2.0 * a + time * 1.1) + 0.38 * sin(3.0 * a - time * 1.5 + 1.7);
    } else {
        let s = mx * 0.0058;
        bend = 0.62 * sin(s + time * 1.1) + 0.38 * sin(s * 2.1 - time * 1.5 + 1.7);
    }
    let nn = grad / o.g;
    o.n = vec2f(cs * nn.x - sn * nn.y, sn * nn.x + cs * nn.y);
    o.d = (l - radius) / o.g + swell * bend;
    return o;
}

// How much each sample, from the red end to the blue end, gives to each channel.
fn spectrum(i: i32) -> vec3f {
    switch i {
        case 0: { return vec3f(0.571, 0.0, 0.0); }
        case 1: { return vec3f(0.343, 0.206, 0.0); }
        case 2: { return vec3f(0.086, 0.588, 0.086); }
        case 3: { return vec3f(0.0, 0.206, 0.343); }
        default: { return vec3f(0.0, 0.0, 0.571); }
    }
}

// The screen at `s` points, blurred by `r` points, split into a rainbow
// along `split`.
fn lensed(s: vec2f, split: vec2f, r: f32) -> vec3f {
    let px = G.ppp;
    if (dot(split, split) < 0.0625) {
        return sample_bg(s * px, r * px);
    }
    var o = vec3f(0.0);
    for (var i = 0; i < 5; i++) {
        let along = f32(i) / 4.0 * 2.0 - 1.0;
        o += sample_bg((s + split * along) * px, r * px) * spectrum(i);
    }
    return o;
}

fn edge_sdf(p: vec2f, half: vec2f, radius: f32) -> f32 {
    let r = min(radius, min(half.x, half.y));
    let q = abs(p) - (half - r);
    return length(max(q, vec2f(0.0))) + min(max(q.x, q.y), 0.0) - r;
}

// Where a point is along the edge, clockwise from the top centre; .y is the
// whole perimeter.
fn perimeter_at(p: vec2f, half: vec2f, r: f32) -> vec2f {
    let ex = max(half.x - r, 0.0);
    let ey = max(half.y - r, 0.0);
    let arc = 0.5 * PI * r;
    let P = 4.0 * (ex + ey + arc);
    let ax = abs(p.x);
    let ay = abs(p.y);
    if (ax > ex && ay > ey) {
        let v = p - vec2f(sign(p.x) * ex, sign(p.y) * ey);
        var a: f32;
        var base: f32;
        if (p.x >= 0.0 && p.y < 0.0) {
            a = atan2(v.x, -v.y);
            base = ex;
        } else if (p.x >= 0.0) {
            a = atan2(v.y, v.x);
            base = ex + arc + 2.0 * ey;
        } else if (p.y >= 0.0) {
            a = atan2(-v.x, v.y);
            base = 3.0 * ex + 2.0 * arc + 2.0 * ey;
        } else {
            a = atan2(-v.y, -v.x);
            base = 3.0 * ex + 3.0 * arc + 4.0 * ey;
        }
        return vec2f(base + r * clamp(a, 0.0, 0.5 * PI), P);
    }
    var side_hit = (half.x - ax) < (half.y - ay);
    if (ax > ex) {
        side_hit = true;
    } else if (ay > ey) {
        side_hit = false;
    }
    if (side_hit) {
        if (p.x >= 0.0) {
            return vec2f(ex + arc + (p.y + ey), P);
        }
        return vec2f(3.0 * ex + 3.0 * arc + 2.0 * ey + (ey - p.y), P);
    }
    if (p.y < 0.0) {
        return vec2f(select(P + p.x, p.x, p.x >= 0.0), P);
    }
    return vec2f(ex + 2.0 * arc + 2.0 * ey + (ex - p.x), P);
}

// How thick the colour on the edges is at s along the perimeter, as a share
// of the rim's width.
fn rim_thickness(s: f32, P: f32) -> f32 {
    var t = 0.08;
    for (var i = 0; i < 7; i++) {
        var ds = s - W.lumps[i].x;
        ds -= P * floor(ds / P + 0.5);
        let k = ds / W.lumps[i].y;
        t += W.lumps[i].z * exp(-k * k);
    }
    return t / 1.0498;
}

// Interleaved gradient noise: enough to hide banding, not enough to see.
fn dither(p: vec2f) -> f32 {
    return fract(52.9829189 * fract(dot(p, vec2f(0.06711056, 0.00583715)))) - 0.5;
}

// One colour from the ring of OKLab colours, mixed so neighbours never pass
// through grey.
fn palette_at(u: f32) -> vec3f {
    let count = W.ahead.w;
    let x = fract(u) * count;
    let i = min(floor(x), count - 1.0);
    var j = i + 1.0;
    if (j >= count) {
        j = 0.0;
    }
    var m = fract(x);
    m = m * m * (3.0 - 2.0 * m);
    return mix(W.pal[u32(i)].xyz, W.pal[u32(j)].xyz, m);
}

fn oklab_to_srgb(c: vec3f) -> vec3f {
    var l = c.x + 0.3963377774 * c.y + 0.2158037573 * c.z;
    var m = c.x - 0.1055613458 * c.y - 0.0638541728 * c.z;
    var s = c.x - 0.0894841775 * c.y - 1.2914855480 * c.z;
    l = l * l * l;
    m = m * m * m;
    s = s * s * s;
    let lin = clamp(vec3f(
        4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
        -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
        -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s,
    ), vec3f(0.0), vec3f(1.0));
    return select(1.055 * pow(lin, vec3f(1.0 / 2.4)) - 0.055, 12.92 * lin, lin < vec3f(0.0031308));
}

// The front's colour at a point of its band, in OKLab: the palette flowing
// along it, the warm fringe ahead, the cool one behind and the white line
// riding just behind the front.
fn band_lab(q: vec2f, d: f32, time: f32) -> vec3f {
    let ring = W.f3.w > 0.5;
    let turn = atan2(q.y, q.x);
    let along = q.x * 0.0068;
    var flow = 0.62 + time * 0.13 + d * 0.0015;
    if (ring) {
        flow += turn / (2.0 * PI);
    } else {
        flow += along * 0.2 + 0.05 * sin(q.y * 0.009 + time);
    }
    var lab = palette_at(flow);
    let ka = (d - 30.0) / 50.0;
    let kb = (d + 84.0) / 72.0;
    let kc = (d + 8.0) / 26.0;
    lab = mix(lab, W.ahead.xyz, 0.5 * exp(-ka * ka));
    lab = mix(lab, W.behind.xyz, 0.5 * exp(-kb * kb));
    lab = vec3f(lab.x, lab.yz * 1.22);
    return mix(lab, vec3f(0.99, 0.0, 0.0), 0.7 * (1.0 - W.band.w) * exp(-kc * kc));
}

// The wave's colour at p: its straight rgb, and how much it covers in .a.
fn colour_at(p: vec2f, d: f32, q: vec2f, g: f32, held: f32) -> vec4f {
    let time = W.f1.y;
    let glow = W.f2.w;
    let rim = W.f3.y;
    let size = W.f2.xy;
    let lead = W.band.x;
    let tail = W.band.y;
    let rim_w = W.rim.x;
    let soft = W.rim.y;
    let corner = W.rim.z;
    let uneven = W.rim.w;
    let pulse = W.hair.x;
    let hair_w = W.hair.y;
    let c = p - size * 0.5;
    let inset = max(-edge_sdf(c, size * 0.5, corner), 0.0);
    let near_edge = rim > 0.0 && inset < max(rim_w * 2.2 * (1.0 + 1.9 * uneven), hair_w * 0.5 + 0.75);
    if (glow <= 0.0 && !near_edge) {
        return vec4f(0.0);
    }
    let ring = W.f3.w > 0.5;
    let turn = atan2(q.y, q.x);
    let along = q.x * 0.0068;
    var lobes: f32;
    if (ring) {
        lobes = 0.5 + 0.5 * sin(2.0 * turn + time * 1.4) * cos(turn - time * 0.7 + 1.2);
    } else {
        lobes = 0.5 + 0.5 * sin(along * 1.3 + time * 1.4) * cos(along * 0.6 - time * 0.7 + 1.2);
    }
    var band_a = 0.0;
    if (glow > 0.0 && d < lead) {
        if (d >= 0.0) {
            let k = 1.0 - d / lead;
            band_a = k * k * k * (k * (k * 6.0 - 15.0) + 10.0);
        } else {
            band_a = pow(1.0 - clamp(-d / (tail * mix(0.6, 1.3, lobes)), 0.0, 1.0), 2.3);
        }
        band_a *= glow * W.band.z * mix(0.6, 1.0, exp(-inset / 140.0)) * held;
    }
    let around = atan2(c.y / size.y, c.x / size.x);
    var rim_a = 0.0;
    var hair_a = 0.0;
    var shimmer = 0.5;
    if (near_edge) {
        let edge = perimeter_at(c, size * 0.5, corner);
        var thickness = 1.0;
        if (uneven > 0.0) {
            thickness = max(1.0 + (rim_thickness(edge.x, edge.y) - 1.0) * uneven, 0.04);
        }
        let hk = inset / (rim_w * thickness);
        let hug = exp(-hk * hk);
        let reached = 1.0 - smoothstep(-lead * 0.7, lead * 0.5, d);
        let kept = smoothstep(-soft, soft, d + (W.f0.w - W.f3.x) / g);
        shimmer = 0.5 + 0.5 * sin(time * 3.4 - edge.x / edge.y * 4.0 * PI);
        rim_a = hug * reached * kept * rim * mix(1.0, 0.7 + 0.3 * shimmer, pulse);
        if (hair_w > 0.0) {
            let line = 1.0 - smoothstep(hair_w * 0.5, hair_w * 0.5 + 0.75 / G.ppp, inset);
            let hair_kept = smoothstep(-soft, soft, d + (W.f0.w - W.f4.z) / g);
            hair_a = line * reached * hair_kept * rim * W.hair.z
                * mix(0.5, 1.0, smoothstep(0.1, 1.5, thickness))
                * mix(1.0, 0.55 + 0.45 * shimmer, pulse);
        }
    }
    let a = 1.0 - (1.0 - band_a) * (1.0 - rim_a);
    let total = 1.0 - (1.0 - a) * (1.0 - hair_a);
    if (total <= 0.0005) {
        return vec4f(0.0);
    }
    var lab = band_lab(q, d, time);
    var rim_lab = palette_at(around / (2.0 * PI) + time * (0.12 + 0.25 * pulse) + inset * 0.0012);
    rim_lab = vec3f(rim_lab.x, rim_lab.yz * 1.1);
    lab = mix(lab, rim_lab, rim_a / (rim_a + band_a + 1e-4));
    var rgb = oklab_to_srgb(lab);
    if (hair_a > 0.0) {
        // The edge line leans to white on a dark surface, to near-black on a
        // light one.
        let ink = mix(vec3f(1.0), vec3f(0.05), W.band.w);
        let hair = mix(oklab_to_srgb(rim_lab), ink, W.hair.w * (0.5 + 0.5 * shimmer));
        rgb = (rgb * a * (1.0 - hair_a) + hair * hair_a) / total;
    }
    return vec4f(rgb, total);
}

@fragment
fn fs_wave(in: VOut) -> @location(0) vec4f {
    let p = in.p / G.ppp;
    let f = wave_field(p);
    let d = f.d;
    let energy = W.f1.z;
    let gravity = W.f2.z;
    let held = held_at(p);

    // The screen, through the swell.
    var s = p;
    var split = vec2f(0.0);
    if (W.lens.x > 0.5) {
        var width = W.lens.z * 1.5;
        if (d > 0.0) {
            width = W.lens.z * 0.85;
        }
        let u = d / width;
        let lift = exp(-u * u);
        let r = max(length(f.raw), 1.0);
        let swollen = f.n * energy * W.lens.y * lift * held;
        let inward = f.raw / r;
        s = p - swollen + inward * gravity * exp(-r / 900.0) * held;
        split = (swollen - inward * gravity * exp(-r / 240.0) * held) * W.lens.w;
    }
    // The progressive blur, read where the pixel is.
    var reach = W.blur.z;
    if (d > 0.0) {
        reach = W.blur.y;
    }
    let bu = d / reach;
    let radius = energy * W.blur.x * exp(-bu * bu) * held;

    // How much of the pixel the wave owns: where the lens moves, splits or
    // blurs the screen.
    let moved = max(smoothstep(0.03, 0.4, length(s - p)), smoothstep(0.03, 0.4, length(split)));
    let own = max(moved, smoothstep(0.0, 0.6, radius));

    let cl = colour_at(p, d, f.q, f.g, held);
    if (own <= 0.0 && cl.a <= 0.0005) {
        discard;
    }
    var col = vec4f(0.0);
    if (own > 0.0) {
        col = vec4f(lensed(s, split, radius), 1.0) * own;
    }
    if (cl.a <= 0.0005) {
        return vec4f(col.rgb + vec3f(dither(in.p) / 255.0) * col.a, col.a);
    }
    // The colour over the screen, premultiplied.
    let noise = dither(in.p) * 2.0 / 255.0;
    let ov = clamp(cl.a + noise, 0.0, 1.0);
    return vec4f(col.rgb * (1.0 - ov) + clamp(cl.rgb + noise, vec3f(0.0), vec3f(1.0)) * ov, col.a * (1.0 - ov) + ov);
}
