// Instanced squircle: fill + inner stroke, analytic anti-aliasing.
// Mirrors lb_design::squircle::sdf.

struct Globals {
    size: vec2<f32>,  // widget size, logical px
    scale: f32,       // device scale factor
    srgb: f32,        // 1.0 if the target format is *Srgb
};
@group(0) @binding(0) var<uniform> g: Globals;

struct Instance {
    @location(0) rect: vec4<f32>,    // x, y, w, h (logical, widget-local)
    @location(1) fill: vec4<f32>,
    @location(2) stroke: vec4<f32>,
    @location(3) params: vec4<f32>,  // radius, n, stroke_width, _
};

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) local: vec2<f32>,
    @location(1) @interpolate(flat) rect: vec4<f32>,
    @location(2) @interpolate(flat) fill: vec4<f32>,
    @location(3) @interpolate(flat) stroke: vec4<f32>,
    @location(4) @interpolate(flat) params: vec4<f32>,
};

fn corner(i: u32) -> vec2<f32> {
    var c = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 0.0), vec2<f32>(0.0, 1.0),
        vec2<f32>(0.0, 1.0), vec2<f32>(1.0, 0.0), vec2<f32>(1.0, 1.0),
    );
    return c[i];
}

@vertex
fn vs_main(@builtin(vertex_index) vi: u32, inst: Instance) -> VsOut {
    let m = 2.0; // AA margin, logical px
    let ext = inst.rect.zw + vec2<f32>(2.0 * m);
    let local = corner(vi) * ext - vec2<f32>(m);
    let p = inst.rect.xy + local;
    var o: VsOut;
    o.pos = vec4<f32>(p.x / g.size.x * 2.0 - 1.0, 1.0 - p.y / g.size.y * 2.0, 0.0, 1.0);
    o.local = local;
    o.rect = inst.rect;
    o.fill = inst.fill;
    o.stroke = inst.stroke;
    o.params = inst.params;
    return o;
}

fn sdf(p: vec2<f32>, size: vec2<f32>, radius: f32, n: f32) -> f32 {
    let r = min(radius, min(size.x, size.y) * 0.5);
    let h = size * 0.5;
    let q = abs(p - h) - (h - vec2<f32>(r));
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
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let radius = in.params.x;
    let n = in.params.y;
    let sw = in.params.z;
    let d = sdf(in.local, in.rect.zw, radius, n);

    let coverage = clamp(0.5 - d * g.scale, 0.0, 1.0);

    var fill = in.fill;
    var stroke = in.stroke;
    if (g.srgb > 0.5) {
        fill = vec4<f32>(to_linear(fill.rgb), fill.a);
        stroke = vec4<f32>(to_linear(stroke.rgb), stroke.a);
    }

    // Inner stroke band: d in (-sw, 0].
    let band = clamp(0.5 + (d + sw) * g.scale, 0.0, 1.0) * stroke.a * select(0.0, 1.0, sw > 0.0);
    let out_a = band + fill.a * (1.0 - band);
    let rgb = (stroke.rgb * band + fill.rgb * fill.a * (1.0 - band)) / max(out_a, 1e-5);
    return vec4<f32>(rgb, out_a * coverage);
}