// Bloom: halving the scene down a chain of textures, then adding each level,
// blurred, back into the one above. See post.rs.

@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var linear: sampler;

struct Full {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

// One triangle over the whole target, with texture coordinates.
@vertex
fn vs_bloom(@builtin(vertex_index) i: u32) -> Full {
    let xy = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u)) * 2.0 - 1.0;
    var out: Full;
    out.clip = vec4<f32>(xy, 0.0, 1.0);
    out.uv = vec2<f32>(xy.x * 0.5 + 0.5, 0.5 - xy.y * 0.5);
    return out;
}

// The source `dx`, `dy` of its texels away from `uv`. Never negative, and
// never more than half floats hold, so nothing dark or infinite spreads.
fn at(uv: vec2<f32>, dx: f32, dy: f32) -> vec3<f32> {
    let texel = 1.0 / vec2<f32>(textureDimensions(source));
    let c = textureSampleLevel(source, linear, uv + vec2<f32>(dx, dy) * texel, 0.0).rgb;
    return clamp(c, vec3<f32>(0.0), vec3<f32>(60000.0));
}

// The thirteen taps of the halving filter: a centre, an inner ring of four
// one texel out, an outer ring of eight two out.
struct Taps {
    a: vec3<f32>, b: vec3<f32>, c: vec3<f32>,
    d: vec3<f32>, e: vec3<f32>, f: vec3<f32>,
    g: vec3<f32>, h: vec3<f32>, i: vec3<f32>,
    j: vec3<f32>, k: vec3<f32>, l: vec3<f32>, m: vec3<f32>,
};

fn taps(uv: vec2<f32>) -> Taps {
    var t: Taps;
    t.a = at(uv, -2.0, -2.0);
    t.b = at(uv, 0.0, -2.0);
    t.c = at(uv, 2.0, -2.0);
    t.d = at(uv, -2.0, 0.0);
    t.e = at(uv, 0.0, 0.0);
    t.f = at(uv, 2.0, 0.0);
    t.g = at(uv, -2.0, 2.0);
    t.h = at(uv, 0.0, 2.0);
    t.i = at(uv, 2.0, 2.0);
    t.j = at(uv, -1.0, -1.0);
    t.k = at(uv, 1.0, -1.0);
    t.l = at(uv, -1.0, 1.0);
    t.m = at(uv, 1.0, 1.0);
    return t;
}

@fragment
fn fs_down(in: Full) -> @location(0) vec4<f32> {
    let t = taps(in.uv);
    let c = t.e * 0.125
        + (t.a + t.c + t.g + t.i) * 0.03125
        + (t.b + t.d + t.f + t.h) * 0.0625
        + (t.j + t.k + t.l + t.m) * 0.125;
    return vec4<f32>(c, 1.0);
}

// A block of the scene weighted down by its brightness, so a single
// blazing pixel can't flicker a whole blotch of bloom on and off.
fn karis(avg: vec3<f32>) -> vec4<f32> {
    let w = 1.0 / (1.0 + dot(avg, vec3<f32>(0.2126, 0.7152, 0.0722)));
    return vec4<f32>(avg * w, w);
}

// The first halving reads the full-size scene, the costliest pass, so it
// takes four bilinear taps, each averaging a 2x2 block, where the rest take
// thirteen. Each block is weighted by `karis`.
@fragment
fn fs_down_first(in: Full) -> @location(0) vec4<f32> {
    let sum = karis(at(in.uv, -1.0, -1.0))
        + karis(at(in.uv, 1.0, -1.0))
        + karis(at(in.uv, -1.0, 1.0))
        + karis(at(in.uv, 1.0, 1.0));
    return vec4<f32>(sum.rgb / sum.w, 1.0);
}

// The level below, blurred with a 3x3 tent as it is drawn up into the
// target, which adds it to what is there.
@fragment
fn fs_up(in: Full) -> @location(0) vec4<f32> {
    let c = at(in.uv, 0.0, 0.0) * 4.0
        + (at(in.uv, -1.0, 0.0) + at(in.uv, 1.0, 0.0) + at(in.uv, 0.0, -1.0) + at(in.uv, 0.0, 1.0)) * 2.0
        + at(in.uv, -1.0, -1.0) + at(in.uv, 1.0, -1.0) + at(in.uv, -1.0, 1.0) + at(in.uv, 1.0, 1.0);
    return vec4<f32>(c / 16.0, 1.0);
}
