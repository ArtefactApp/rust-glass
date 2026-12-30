// Everything that is not glass: fills, strokes, shadows, text, icons, images.

struct Shape {
    rect: vec4f,
    uv: vec4f,          // texture coords, or gradient direction in xy
    color: vec4f,
    color2: vec4f,
    radius: vec2f,
    stroke: f32,
    soft: f32,
    clip: vec4f,
    kind: u32,
    mask: u32,
    power: f32,
    pad: f32,
};

@group(0) @binding(3) var<storage, read> shapes: array<Shape>;
@group(1) @binding(0) var glyphs: texture_2d<f32>;
@group(1) @binding(1) var sprites: texture_2d<f32>;
@group(2) @binding(0) var image: texture_2d<f32>;

const RRECT: u32 = 0u;
const GLYPH: u32 = 1u;
const SPRITE: u32 = 2u;
const IMAGE: u32 = 3u;
const ARC: u32 = 4u;
const LINE: u32 = 5u;
// The inside of glass drawn at half resolution: premultiplied, scaled up.
const HALF: u32 = 6u;
// A cached layer: premultiplied, times its opacity.
const LAYER: u32 = 7u;
// A cached layer pouring into a rectangle: uv is the page, color the
// rectangle, radius.x how far.
const GENIE: u32 = 8u;

// The shape travels to the fragment shader as flat values, read once per
// corner: read per pixel from the storage buffer it cost a fetch through the
// texture unit on every pixel of every shape, half of a frame that only
// composites on a phone's GPU.
struct VOut {
    @builtin(position) pos: vec4f,
    @location(0) p: vec2f,
    @location(1) t: vec2f,
    @location(2) @interpolate(flat) rect: vec4f,
    @location(3) @interpolate(flat) uv: vec4f,
    @location(4) @interpolate(flat) color: vec4f,
    @location(5) @interpolate(flat) color2: vec4f,
    // radius.xy, stroke, soft
    @location(6) @interpolate(flat) form: vec4f,
    @location(7) @interpolate(flat) clip: vec4f,
    // kind, mask
    @location(8) @interpolate(flat) km: vec2u,
    @location(9) @interpolate(flat) power: f32,
};

@vertex
fn vs(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> VOut {
    let s = shapes[ii];
    let c = quad_corner(vi);
    var lo = s.rect.xy;
    var hi = s.rect.zw;
    if (s.kind == LINE) {
        let r = s.stroke + 1.0;
        lo = min(s.rect.xy, s.rect.zw) - r;
        hi = max(s.rect.xy, s.rect.zw) + r;
    } else if (s.kind == RRECT || s.kind == ARC) {
        let e = s.soft * 2.5 + 1.0;
        lo -= e;
        hi += e;
    }
    var o: VOut;
    o.p = mix(lo, hi, c);
    o.t = mix(s.uv.xy, s.uv.zw, c);
    // Turned text and icons: pad is 1, color2.xy the pivot (pixels), color2.z the angle.
    if (s.pad != 0.0 && (s.kind == GLYPH || s.kind == SPRITE)) {
        let d = o.p - s.color2.xy;
        let cs = cos(s.color2.z);
        let sn = sin(s.color2.z);
        o.p = s.color2.xy + vec2f(d.x * cs - d.y * sn, d.x * sn + d.y * cs);
    }
    o.pos = to_ndc(o.p);
    o.rect = s.rect;
    o.uv = s.uv;
    o.color = s.color;
    o.color2 = s.color2;
    o.form = vec4f(s.radius, s.stroke, s.soft);
    o.clip = s.clip;
    o.km = vec2u(s.kind, s.mask);
    o.power = s.power;
    return o;
}

@fragment
fn fs(in: VOut) -> @location(0) vec4f {
    let s = Shape(in.rect, in.uv, in.color, in.color2, in.form.xy, in.form.z, in.form.w, in.clip, in.km.x, in.km.y, in.power, 0.0);
    let p = in.p;
    var cov = 1.0;
    var color = s.color;
    let center = (s.rect.xy + s.rect.zw) * 0.5;
    let half = (s.rect.zw - s.rect.xy) * 0.5;

    if (s.kind == LAYER) {
        let t = textureSampleLevel(image, samp, in.t, 0.0);
        var round = 1.0;
        if (s.radius.y > 0.0) {
            round = edge_aa(sd_squircle(p - center, half, vec2f(s.radius.y), 2.0).x);
        }
        return t * s.color.a * round * clip_coverage(s.clip, p) * mask_coverage(s.mask, p);
    }
    if (s.kind == GENIE) {
        let k = s.radius.x;
        // Work with the target lying further down: swap and flip to suit.
        let gap = (s.color.xy + s.color.zw) - (s.uv.xy + s.uv.zw);
        let sideways = abs(gap.x) > abs(gap.y);
        var q = p;
        var page = s.uv;
        var to = s.color;
        if (sideways) {
            q = p.yx;
            page = page.yxwz;
            to = to.yxwz;
        }
        let flip = to.y + to.w < page.y + page.w;
        if (flip) {
            q.y = -q.y;
            page = vec4f(page.x, -page.w, page.z, -page.y);
            to = vec4f(to.x, -to.w, to.z, -to.y);
        }
        // The funnel forms first, then the page slides down it.
        let form = smoothstep(0.0, 0.45, k);
        let slide = smoothstep(0.2, 1.0, k);
        let a0 = mix(page.y, to.y, slide);
        let a1 = mix(page.w, to.w, form);
        let narrow = smoothstep(page.y, max(to.y, page.y + 1.0), q.y) * form;
        let l = mix(page.x, to.x, narrow);
        let r = mix(page.z, to.z, narrow);
        let cover = clamp(min(q.x - l, r - q.x) + 0.5, 0.0, 1.0) * clamp(min(q.y - a0, a1 - q.y) + 0.5, 0.0, 1.0);
        var src = vec2f(
            mix(page.x, page.z, clamp((q.x - l) / max(r - l, 1.0), 0.0, 1.0)),
            mix(page.y, page.w, clamp((q.y - a0) / max(a1 - a0, 1.0), 0.0, 1.0)),
        );
        if (flip) {
            src.y = -src.y;
        }
        if (sideways) {
            src = src.yx;
        }
        let t = textureSampleLevel(image, samp, (src - s.uv.xy) / vec2f(textureDimensions(image)), 0.0);
        return t * s.color2.a * cover * (1.0 - smoothstep(0.88, 1.0, k));
    }
    if (s.kind == HALF) {
        let t = textureSampleLevel(image, samp, in.t, 0.0);
        return t * clip_coverage(s.clip, p) * mask_coverage(s.mask, p);
    }
    if (s.kind == GLYPH) {
        cov = textureSampleLevel(glyphs, samp, in.t, 0.0).r;
    } else if (s.kind == SPRITE) {
        let t = textureSampleLevel(sprites, samp, in.t, 0.0);
        color = vec4f(t.rgb / max(t.a, 1e-4), t.a * s.color.a);
    } else if (s.kind == LINE) {
        let a = s.rect.xy;
        let ab = s.rect.zw - a;
        let h = clamp(dot(p - a, ab) / max(dot(ab, ab), 1e-5), 0.0, 1.0);
        let d = length(p - a - ab * h) - s.stroke;
        cov = edge_aa(d);
    } else if (s.kind == ARC) {
        // radius.x = start angle, radius.y = sweep, round caps
        let q = p - center;
        let rr = min(half.x, half.y) - s.stroke;
        var ang = atan2(q.y, q.x) - s.radius.x;
        ang = ang - floor(ang / 6.2831853) * 6.2831853;
        var d: f32;
        if (ang <= s.radius.y) {
            d = abs(length(q) - rr) - s.stroke;
        } else {
            let e0 = vec2f(cos(s.radius.x), sin(s.radius.x)) * rr;
            let e = s.radius.x + s.radius.y;
            let e1 = vec2f(cos(e), sin(e)) * rr;
            d = min(length(q - e0), length(q - e1)) - s.stroke;
        }
        cov = edge_aa(d);
        // The round cap before the start keeps the start color.
        var at = clamp(ang / max(s.radius.y, 1e-3), 0.0, 1.0);
        if (ang > s.radius.y && 6.2831853 - ang < ang - s.radius.y) {
            at = 0.0;
        }
        color = mix(s.color, s.color2, at);
    } else {
        let d = sd_squircle(p - center, half, s.radius, s.power).x;
        if (s.stroke > 0.0) {
            cov = edge_aa(abs(d + s.stroke * 0.5) - s.stroke * 0.5);
        } else if (s.soft > 0.0) {
            cov = 1.0 / (1.0 + exp(d / (s.soft * 0.42)));
        } else {
            cov = edge_aa(d);
        }
        if (s.kind == IMAGE) {
            let texels = abs(s.uv.zw - s.uv.xy) * vec2f(textureDimensions(image));
            let ratio = texels / max(half * 2.0, vec2f(1.0));
            let lod = max(log2(max(max(ratio.x, ratio.y), 0.001)), 0.0);
            let t = textureSampleLevel(image, samp, in.t, lod);
            color = vec4f(t.rgb * s.color.rgb, t.a * s.color.a);
        } else {
            let t = clamp(dot((p - s.rect.xy) / max(half * 2.0, vec2f(1.0)), s.uv.xy), 0.0, 1.0);
            color = mix(s.color, s.color2, t);
        }
    }

    let a = color.a * cov * clip_coverage(s.clip, p) * mask_coverage(s.mask, p);
    return vec4f(color.rgb * a, a);
}
