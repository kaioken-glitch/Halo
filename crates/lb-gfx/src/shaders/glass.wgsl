// Dual-Kawase blur (down/up) + glass composite. One fullscreen triangle per pass.

struct Params {
    rect: vec4<f32>,   // exact panel rect in target px: x, y, w, h
    tex: vec4<f32>,    // blur texture rect in target px: x, y, w, h
    tint: vec4<f32>,   // sRGB rgb + alpha
    offset: f32,
    saturation: f32,
    highlight: f32,
    radius: f32,       // px
    n: f32,
    srgb: f32,
    scale: f32,
    _pad: f32,
};

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var smp: sampler;
@group(0) @binding(2) var<uniform> p: Params;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs(@builtin(vertex_index) i: u32) -> VsOut {
    let x = f32((i << 1u) & 2u);
    let y = f32(i & 2u);
    var o: VsOut;
    o.pos = vec4<f32>(x * 2.0 - 1.0, 1.0 - y * 2.0, 0.0, 1.0);
    o.uv = vec2<f32>(x, y);
    return o;
}

fn tap(uv: vec2<f32>) -> vec4<f32> {
    return textureSampleLevel(src, smp, uv, 0.0);
}

@fragment
fn fs_down(in: VsOut) -> @location(0) vec4<f32> {
    let px = 1.0 / vec2<f32>(textureDimensions(src));
    let o = p.offset;
    var s = tap(in.uv) * 4.0;
    s += tap(in.uv + vec2<f32>(-px.x, -px.y) * o);
    s += tap(in.uv + vec2<f32>(px.x, -px.y) * o);
    s += tap(in.uv + vec2<f32>(-px.x, px.y) * o);
    s += tap(in.uv + vec2<f32>(px.x, px.y) * o);
    return s / 8.0;
}

@fragment
fn fs_up(in: VsOut) -> @location(0) vec4<f32> {
    let hp = 0.5 / vec2<f32>(textureDimensions(src)) * p.offset;
    var s = tap(in.uv + vec2<f32>(-hp.x * 2.0, 0.0));
    s += tap(in.uv + vec2<f32>(-hp.x, hp.y)) * 2.0;
    s += tap(in.uv + vec2<f32>(0.0, hp.y * 2.0));
    s += tap(in.uv + vec2<f32>(hp.x, hp.y)) * 2.0;
    s += tap(in.uv + vec2<f32>(hp.x * 2.0, 0.0));
    s += tap(in.uv + vec2<f32>(hp.x, -hp.y)) * 2.0;
    s += tap(in.uv + vec2<f32>(0.0, -hp.y * 2.0));
    s += tap(in.uv + vec2<f32>(-hp.x, -hp.y)) * 2.0;
    return s / 12.0;
}

fn sdf(q0: vec2<f32>, size: vec2<f32>, radius: f32, n: f32) -> f32 {
    let r = min(radius, min(size.x, size.y) * 0.5);
    let h = size * 0.5;
    let q = abs(q0 - h) - (h - vec2<f32>(r));
    if (r > 0.0 && q.x > 0.0 && q.y > 0.0) {
        let u = q / r;
        let f = pow(u.x, n) + pow(u.y, n) - 1.0;
        let gr = (n / r) * vec2<f32>(pow(u.x, n - 1.0), pow(u.y, n - 1.0));
        return f / length(gr);
    }
    return max(q.x, q.y) - r;
}

fn to_linear(c: vec3<f32>) -> vec3<f32> {
    let lo = c / 12.92;
    let hi = pow((c + vec3<f32>(0.055)) / 1.055, vec3<f32>(2.4));
    return select(hi, lo, c <= vec3<f32>(0.04045));
}

@fragment
fn fs_composite(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let d = sdf(pos.xy - p.rect.xy, p.rect.zw, p.radius, p.n);
    let cov = clamp(0.5 - d, 0.0, 1.0);
    if (cov <= 0.0) {
        discard;
    }

    let uv = (pos.xy - p.tex.xy) / p.tex.zw;
    var c = tap(uv).rgb;

    // Saturation boost.
    let l = dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
    c = mix(vec3<f32>(l), c, p.saturation);

    // Luminance tint.
    var tint = p.tint.rgb;
    if (p.srgb > 0.5) {
        tint = to_linear(tint);
    }
    c = mix(c, tint, p.tint.a);

    // 1 logical px inner highlight.
    let band = clamp(0.5 + d + p.scale, 0.0, 1.0);
    c = mix(c, vec3<f32>(1.0), band * p.highlight);

    return vec4<f32>(c, cov);
}