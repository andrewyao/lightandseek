// WebGL2-safe: uniform blocks only (the frame's globals, and one figure's
// bones at a time, bound at an offset), per-instance data in vertex
// attributes, no storage buffers. Colours arrive linear.

struct Globals {
    view_proj: mat4x4<f32>,
    // World to each shadow cascade's clip space, finest first.
    sun_view_proj: array<mat4x4<f32>, 3>,
    // Each cascade's half width in metres, then the maps' resolution.
    cascades: vec4<f32>,
    // Clip space back to the world, for the sky's view rays.
    inv_view_proj: mat4x4<f32>,
    eye: vec4<f32>,
    // Unit vector toward the sun.
    sun: vec4<f32>,
    sky: vec4<f32>,
    ground: vec4<f32>,
    // Fog start, fog end, 1 when the target needs sRGB encoding here, 1 when
    // the target is HDR and the post pass tone maps.
    fog: vec4<f32>,
    // Seconds, for water that moves.
    clock: vec4<f32>,
    // The map's colour grade, as `grade` in tone.wgsl takes it.
    grade: array<vec4<f32>, 2>,
};

@group(0) @binding(0) var<uniform> g: Globals;
@group(1) @binding(0) var shadow_map: texture_depth_2d_array;
@group(1) @binding(1) var shadow_sampler: sampler_comparison;
// In a caster pass, in place of the maps: the cascade being drawn.
@group(1) @binding(2) var<uniform> caster: mat4x4<f32>;

// One figure: its suit's linear colour, then each bone's transform from
// the bind pose to the world, as the rows of an affine matrix. 65 is
// `figure::JOINTS`.
struct Skeleton {
    suit: vec4<f32>,
    bones: array<mat3x4<f32>, 65>,
};

@group(2) @binding(0) var<uniform> skeleton: Skeleton;
@group(2) @binding(1) var albedo: texture_2d<f32>;
@group(2) @binding(2) var albedo_sampler: sampler;
// The scenery models' textures, one layer each, repeating; alpha is a
// cutout. Bound in group 2 in place of a figure's skeleton.
@group(2) @binding(3) var model_albedo: texture_2d_array<f32>;
@group(2) @binding(4) var model_sampler: sampler;

const SUN_COLOR: vec3<f32> = vec3<f32>(1.0, 0.94, 0.84);
// Sunlight and skylight before tone mapping: a sunlit white surface lands
// near white, and shade keeps the sky's blue.
const SUN_POWER: f32 = 1.8;
const SKY_POWER: f32 = 1.0;
const GROUND_HALF: f32 = 400.0;
const WEDGE_LIFT: f32 = 0.02;

// `local` is the surface point in the instance's own frame, scaled to world
// units, so patterns stick to a moving shape and keep their physical size.
// `r0`..`r2` turn that frame to world space.
struct Lit {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) color: vec3<f32>,
    @location(2) local: vec3<f32>,
    @location(3) local_n: vec3<f32>,
    @location(4) r0: vec3<f32>,
    @location(5) r1: vec3<f32>,
    @location(6) r2: vec3<f32>,
    @location(7) @interpolate(flat) material: u32,
    // A figure's or model's texture coordinate; unused elsewhere.
    @location(8) uv: vec2<f32>,
    // A model's texture layer; unused elsewhere.
    @location(9) @interpolate(flat) layer: u32,
};

@vertex
fn vs_solid(
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) m0: vec4<f32>,
    @location(3) m1: vec4<f32>,
    @location(4) m2: vec4<f32>,
    @location(5) m3: vec4<f32>,
    @location(6) color: vec4<f32>,
) -> Lit {
    let m = mat4x4<f32>(m0, m1, m2, m3);
    let world = (m * vec4<f32>(pos, 1.0)).xyz;
    // The model is rotation times scale, so each column's length is the
    // scale along that axis.
    let s = vec3<f32>(length(m0.xyz), length(m1.xyz), length(m2.xyz));
    var out: Lit;
    out.clip = g.view_proj * vec4<f32>(world, 1.0);
    out.world = world;
    out.color = color.rgb;
    out.local = pos * s;
    // Scaling a shape by s scales its normals by 1 / s.
    out.local_n = normal / s;
    out.r0 = m0.xyz / s.x;
    out.r1 = m1.xyz / s.y;
    out.r2 = m2.xyz / s.z;
    out.material = u32(color.a + 0.5);
    return out;
}

// The instance as the sun sees it, for the shadow map.
@vertex
fn vs_shadow(
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) m0: vec4<f32>,
    @location(3) m1: vec4<f32>,
    @location(4) m2: vec4<f32>,
    @location(5) m3: vec4<f32>,
    @location(6) color: vec4<f32>,
) -> @builtin(position) vec4<f32> {
    let m = mat4x4<f32>(m0, m1, m2, m3);
    // A light source casts no shadow: put it behind the sun's far plane.
    if u32(color.a + 0.5) == GLOW {
        return vec4<f32>(0.0, 0.0, -2.0, 1.0);
    }
    return caster * m * vec4<f32>(pos, 1.0);
}

// The four bones a vertex follows, mixed by their weights.
fn bone(joints: vec4<u32>, weights: vec4<f32>) -> mat3x4<f32> {
    return skeleton.bones[joints.x] * weights.x + skeleton.bones[joints.y] * weights.y
        + skeleton.bones[joints.z] * weights.z + skeleton.bones[joints.w] * weights.w;
}

// A skinned figure.
@vertex
fn vs_figure(
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec4<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) joints: vec4<u32>,
    @location(4) weights: vec4<f32>,
) -> Lit {
    let m = bone(joints, weights);
    let world = vec4<f32>(pos, 1.0) * m;
    var out: Lit;
    out.clip = g.view_proj * vec4<f32>(world, 1.0);
    out.world = world;
    out.color = skeleton.suit.rgb;
    out.uv = uv;
    // Plain, so no pattern needs a frame of its own: the world will do.
    out.local = world;
    out.local_n = vec4<f32>(normal.xyz, 0.0) * m;
    out.r0 = vec3<f32>(1.0, 0.0, 0.0);
    out.r1 = vec3<f32>(0.0, 1.0, 0.0);
    out.r2 = vec3<f32>(0.0, 0.0, 1.0);
    out.material = PLAIN;
    return out;
}

@vertex
fn vs_figure_shadow(
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec4<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) joints: vec4<u32>,
    @location(4) weights: vec4<f32>,
) -> @builtin(position) vec4<f32> {
    let world = vec4<f32>(pos, 1.0) * bone(joints, weights);
    return caster * vec4<f32>(world, 1.0);
}

// A scenery model, turned and scaled, its vertex shade and the instance's
// tint carried in `color`.
@vertex
fn vs_model(
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec4<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) extra: vec4<u32>,
    @location(4) m0: vec4<f32>,
    @location(5) m1: vec4<f32>,
    @location(6) m2: vec4<f32>,
    @location(7) m3: vec4<f32>,
    @location(8) tint: vec4<f32>,
) -> Lit {
    let m = mat4x4<f32>(m0, m1, m2, m3);
    let world = (m * vec4<f32>(pos, 1.0)).xyz;
    var out: Lit;
    out.clip = g.view_proj * vec4<f32>(world, 1.0);
    out.world = world;
    out.color = tint.rgb * (f32(extra.y) / 255.0);
    out.uv = uv;
    out.layer = extra.x;
    // As in `vs_solid`: scaling by s scales normals by 1 / s.
    let s = vec3<f32>(length(m0.xyz), length(m1.xyz), length(m2.xyz));
    out.local = pos * s;
    out.local_n = normal.xyz / s;
    out.r0 = m0.xyz / s.x;
    out.r1 = m1.xyz / s.y;
    out.r2 = m2.xyz / s.z;
    out.material = PLAIN;
    return out;
}

struct Cutout {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) @interpolate(flat) layer: u32,
};

// A model as the sun sees it, its texture along to cut leaves out.
@vertex
fn vs_model_shadow(
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec4<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) extra: vec4<u32>,
    @location(4) m0: vec4<f32>,
    @location(5) m1: vec4<f32>,
    @location(6) m2: vec4<f32>,
    @location(7) m3: vec4<f32>,
    @location(8) tint: vec4<f32>,
) -> Cutout {
    let m = mat4x4<f32>(m0, m1, m2, m3);
    var out: Cutout;
    out.clip = caster * m * vec4<f32>(pos, 1.0);
    out.uv = uv;
    out.layer = extra.x;
    return out;
}

// The cutout's threshold: texels less opaque than this are not there.
const CUTOUT: f32 = 0.5;

@fragment
fn fs_model_shadow(in: Cutout) {
    if textureSample(model_albedo, model_sampler, in.uv, in.layer).a < CUTOUT {
        discard;
    }
}

// A square under the eye, big enough that fog hides its edge.
@vertex
fn vs_ground(@builtin(vertex_index) i: u32) -> Lit {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0), vec2<f32>(-1.0, 1.0), vec2<f32>(1.0, 1.0),
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, 1.0), vec2<f32>(1.0, -1.0),
    );
    let c = corners[i] * GROUND_HALF + g.eye.xz;
    let world = vec3<f32>(c.x, 0.0, c.y);
    var out: Lit;
    out.clip = g.view_proj * vec4<f32>(world, 1.0);
    out.world = world;
    out.color = g.ground.rgb;
    out.local = world;
    out.local_n = vec3<f32>(0.0, 1.0, 0.0);
    out.r0 = vec3<f32>(1.0, 0.0, 0.0);
    out.r1 = vec3<f32>(0.0, 1.0, 0.0);
    out.r2 = vec3<f32>(0.0, 0.0, 1.0);
    out.material = u32(g.ground.a + 0.5);
    return out;
}

// How much sun reaches `world`: 1 in full light, 0 in shadow, read from
// the finest cascade that holds it. Points outside every cascade are lit.
// Pushing the point out along its normal, by a cascade's own texel size,
// keeps a surface from shadowing itself.
fn sunlight(world: vec3<f32>, n: vec3<f32>) -> f32 {
    let res = g.cascades.w;
    // Each tap blends 2x2 texels; the outermost reach a texel and a half
    // from the centre, so a point needs that margin to its map's edge.
    let edge = 2.0 / res;
    for (var i = 0; i < 3; i++) {
        let texel = 2.0 * g.cascades[i] / res;
        let p = g.sun_view_proj[i] * vec4<f32>(world + n * (1.5 * texel), 1.0);
        let uv = vec2<f32>(p.x * 0.5 + 0.5, 0.5 - p.y * 0.5);
        let inside = all(uv >= vec2<f32>(edge)) && all(uv <= vec2<f32>(1.0 - edge)) && p.z <= 1.0;
        if inside {
            // Four taps a texel apart soften edges over about four texels.
            var lit = 0.0;
            for (var t = 0; t < 4; t++) {
                let o = vec2<f32>(f32(t & 1) - 0.5, f32(t >> 1u) - 0.5) * 2.0 / res;
                lit += textureSampleCompareLevel(shadow_map, shadow_sampler, uv + o, i, p.z);
            }
            return lit * 0.25;
        }
    }
    return 1.0;
}

// Material ids, matching `Material` in draw.rs.
const PLAIN: u32 = 0u;
const WOOD: u32 = 1u;
const BRICK: u32 = 2u;
const PLASTER: u32 = 3u;
const CONCRETE: u32 = 4u;
const ASPHALT: u32 = 5u;
const TILE: u32 = 6u;
const GRASS: u32 = 7u;
const FOLIAGE: u32 = 8u;
const FABRIC: u32 = 9u;
const METAL: u32 = 10u;
const WATER: u32 = 11u;
const GLOW: u32 = 12u;
const BARK: u32 = 13u;
const STONE: u32 = 14u;
// How much brighter than its colour a glowing surface shines, and how much
// of the usual fog it takes.
const GLOW_GAIN: f32 = 2.2;
const GLOW_FOG: f32 = 0.35;

// The step for finite-difference bumps, in world units.
const BUMP_STEP: f32 = 0.004;

fn hash(p: vec2<i32>) -> f32 {
    var h = (bitcast<u32>(p.x) * 0x8da6b343u) ^ (bitcast<u32>(p.y) * 0xd8163841u);
    h = (h ^ (h >> 15u)) * 0x2c1b3c6du;
    h = (h ^ (h >> 12u)) * 0x297a2d39u;
    h = h ^ (h >> 15u);
    return f32(h >> 8u) / 16777216.0;
}

// Smooth value noise in [0, 1].
fn noise(p: vec2<f32>) -> f32 {
    let i = vec2<i32>(floor(p));
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = hash(i);
    let b = hash(i + vec2<i32>(1, 0));
    let c = hash(i + vec2<i32>(0, 1));
    let d = hash(i + vec2<i32>(1, 1));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

fn fbm(p: vec2<f32>) -> f32 {
    return 0.5 * noise(p) + 0.3 * noise(p * 2.03 + 17.0) + 0.2 * noise(p * 4.01 + 41.0);
}

// A running-bond grid of `size` cells with `gap` joints: the cell, and how
// much of a pixel `fw` across around `uv` is joint. Every other row shifts
// by `shift` cells. Joints thinner than a pixel blend toward their share
// of the surface instead of flickering.
fn bond(uv: vec2<f32>, size: vec2<f32>, gap: f32, shift: f32, fw: f32) -> vec3<f32> {
    let row = floor(uv.y / size.y);
    let x = uv.x / size.x + shift * f32(i32(row) & 1);
    let f = vec2<f32>(fract(x) * size.x, fract(uv.y / size.y) * size.y);
    let sharp = clamp((gap - min(f.x, f.y)) / max(fw, 1e-4) + 0.5, 0.0, 1.0);
    let share = gap / size.x + gap / size.y;
    let joint = mix(sharp, share, smoothstep(0.5 * gap, 2.0 * gap, fw));
    return vec3<f32>(floor(x), row, joint);
}

// Material `id` over linear colour `c` at `uv` (world units across the
// surface), seen through a pixel `fw` across: the albedo, and a height in
// [0, 1] for bumps.
fn pattern(id: u32, c: vec3<f32>, uv: vec2<f32>, fw: f32) -> vec4<f32> {
    switch id {
        case WOOD: {
            let grain = fbm(vec2<f32>(uv.x * 0.7, uv.y * 9.0));
            let rings = fract(grain * 5.0);
            let plank = floor(uv.y / 0.16);
            let seam = select(1.0, 0.0, fract(uv.y / 0.16) < 0.04);
            let tone = (0.84 + 0.2 * rings) * (0.9 + 0.2 * hash(vec2<i32>(i32(plank), 7)));
            return vec4<f32>(c * tone * mix(0.6, 1.0, seam), seam * (0.6 + 0.4 * rings));
        }
        case BRICK: {
            let b = bond(uv, vec2<f32>(0.25, 0.085), 0.012, 0.5, fw);
            let brick = c * (0.75 + 0.4 * hash(vec2<i32>(b.xy))) * (0.88 + 0.24 * noise(uv * 30.0));
            let mortar = vec3<f32>(0.4, 0.38, 0.35);
            return vec4<f32>(mix(brick, mortar, b.z), 1.0 - b.z);
        }
        case PLASTER: {
            let n = fbm(uv * 3.0);
            return vec4<f32>(c * (0.95 + 0.08 * n), noise(uv * 35.0));
        }
        case CONCRETE: {
            let blotch = fbm(uv * 1.2);
            let speck = noise(uv * 60.0);
            return vec4<f32>(c * (0.86 + 0.2 * blotch) * (0.94 + 0.12 * speck), speck);
        }
        case ASPHALT: {
            let grit = noise(uv * 55.0);
            let wear = fbm(uv * 0.4);
            return vec4<f32>(c * (0.8 + 0.3 * grit) * (0.85 + 0.3 * wear), grit);
        }
        case TILE: {
            let b = bond(uv, vec2<f32>(0.25, 0.25), 0.008, 0.0, fw);
            let tile = c * (0.95 + 0.08 * hash(vec2<i32>(b.xy)));
            return vec4<f32>(mix(tile, c * 0.55 + 0.08, b.z), 1.0 - b.z);
        }
        case GRASS: {
            let patches = fbm(uv * 0.25);
            let tufts = fbm(uv * 2.5 + 3.0);
            let blades = noise(uv * vec2<f32>(60.0, 48.0));
            let dry = smoothstep(0.55, 0.8, fbm(uv * 0.12 + 5.0)) * 0.55;
            let clover = smoothstep(0.7, 0.85, fbm(uv * 0.9 + 11.0)) * 0.3;
            var green = c * (0.72 + 0.45 * patches) * (0.8 + 0.25 * tufts) * (0.82 + 0.3 * blades);
            green = mix(green, c * vec3<f32>(0.75, 1.0, 0.85), clover);
            return vec4<f32>(mix(green, c * vec3<f32>(1.5, 1.25, 0.55), dry), blades * 0.6 + tufts * 0.4);
        }
        case FOLIAGE: {
            // Clusters of leaves with dark gaps between, the tips catching
            // a warmer, yellower green.
            let clump = fbm(uv * 3.2);
            let leaf = noise(uv * 26.0);
            let gap = smoothstep(0.25, 0.5, clump);
            let tip = smoothstep(0.65, 0.9, leaf * 0.6 + clump * 0.5);
            let green = c * (0.35 + 0.8 * gap) * (0.82 + 0.3 * leaf);
            return vec4<f32>(mix(green, c * vec3<f32>(1.35, 1.3, 0.6), tip * 0.45), gap * 0.6 + leaf * 0.4);
        }
        case FABRIC: {
            let weave = abs(sin(uv.x * 160.0)) * abs(sin(uv.y * 160.0));
            let tone = 0.92 + 0.1 * fbm(uv * 3.0);
            return vec4<f32>(c * tone * (0.9 + 0.12 * weave), weave);
        }
        case METAL: {
            // Painted or polished: no grain, only faint wear and a ripple
            // in the highlight.
            let smudge = fbm(uv * 2.0);
            return vec4<f32>(c * (0.95 + 0.08 * smudge), smudge);
        }
        case WATER: {
            let ripple = fbm(uv * vec2<f32>(1.6, 2.4));
            return vec4<f32>(c * (0.85 + 0.25 * ripple), ripple);
        }
        case BARK: {
            // Long fissures running up the trunk, and lichen in patches.
            let ridge = noise(vec2<f32>(uv.x * 16.0, uv.y * 1.6));
            let fissure = smoothstep(0.3, 0.62, ridge);
            let flake = noise(uv * vec2<f32>(7.0, 18.0));
            let lichen = smoothstep(0.62, 0.8, fbm(uv * 1.3 + 9.0)) * 0.5;
            let wood = c * mix(0.35, 1.08, fissure) * (0.82 + 0.3 * flake);
            return vec4<f32>(mix(wood, vec3<f32>(0.32, 0.38, 0.22), lichen), fissure * 0.8 + flake * 0.2);
        }
        case STONE: {
            let mass = fbm(uv * 2.2);
            let speck = noise(uv * 45.0);
            let vein = 1.0 - smoothstep(0.0, 0.06, abs(noise(uv * 3.1 + 4.0) - 0.5));
            let rock = c * (0.68 + 0.5 * mass) * (0.88 + 0.2 * speck) * (1.0 - 0.25 * vein);
            return vec4<f32>(rock, mass * 0.7 + speck * 0.3);
        }
        default: {
            return vec4<f32>(c, 0.0);
        }
    }
}

// How deep a material's pattern height runs, in world units.
fn depth(id: u32) -> f32 {
    switch id {
        case BRICK: { return 0.004; }
        case TILE: { return 0.0015; }
        case GRASS: { return 0.003; }
        case FOLIAGE: { return 0.045; }
        case BARK: { return 0.02; }
        case STONE: { return 0.012; }
        case WATER: { return 0.01; }
        case WOOD, CONCRETE, ASPHALT: { return 0.001; }
        default: { return 0.0004; }
    }
}

// The finest feature a material draws that `bond` does not filter, in
// world units: brick rows, plank seams, weave, grit. A pattern fades out as
// a pixel grows past it, before it can alias.
fn feature(id: u32) -> f32 {
    switch id {
        case BRICK: { return 0.04; }
        case TILE: { return 0.1; }
        case WOOD, FABRIC: { return 0.01; }
        case FOLIAGE, WATER, STONE: { return 0.05; }
        case BARK: { return 0.03; }
        default: { return 0.02; }
    }
}

// Sun highlight strength and sharpness.
fn gloss(id: u32) -> vec2<f32> {
    switch id {
        case TILE: { return vec2<f32>(0.35, 60.0); }
        case METAL: { return vec2<f32>(0.6, 40.0); }
        case WATER: { return vec2<f32>(0.9, 120.0); }
        case WOOD: { return vec2<f32>(0.1, 16.0); }
        case FOLIAGE: { return vec2<f32>(0.04, 10.0); }
        case STONE: { return vec2<f32>(0.08, 12.0); }
        case PLASTER, CONCRETE, BRICK: { return vec2<f32>(0.03, 8.0); }
        case FABRIC: { return vec2<f32>(0.04, 6.0); }
        case PLAIN: { return vec2<f32>(0.15, 30.0); }
        default: { return vec2<f32>(0.0, 1.0); }
    }
}

// The patterned albedo and the bumped normal in the instance's frame.
// Albedo blends the three axis projections by how squarely the surface
// faces each; the bump comes from the projection it faces most.
fn surface(id: u32, c: vec3<f32>, p: vec3<f32>, n: vec3<f32>, fw: f32, detail: f32) -> array<vec3<f32>, 2> {
    let w4 = pow(abs(n), vec3<f32>(4.0));
    let w = w4 / (w4.x + w4.y + w4.z);
    let px = pattern(id, c, p.zy, fw);
    let py = pattern(id, c, p.xz, fw);
    let pz = pattern(id, c, p.xy, fw);
    let albedo = px.rgb * w.x + py.rgb * w.y + pz.rgb * w.z;

    var uv = p.xy;
    var tu = vec3<f32>(1.0, 0.0, 0.0);
    var tv = vec3<f32>(0.0, 1.0, 0.0);
    var h = pz.a;
    if w.y >= w.x && w.y >= w.z {
        uv = p.xz;
        tv = vec3<f32>(0.0, 0.0, 1.0);
        h = py.a;
    } else if w.x >= w.z {
        uv = p.zy;
        tu = vec3<f32>(0.0, 0.0, 1.0);
        h = px.a;
    }
    let du = pattern(id, c, uv + vec2<f32>(BUMP_STEP, 0.0), fw).a - h;
    let dv = pattern(id, c, uv + vec2<f32>(0.0, BUMP_STEP), fw).a - h;
    let slope = depth(id) * detail / BUMP_STEP;
    let bumped = normalize(n - slope * (du * tu + dv * tv));
    return array<vec3<f32>, 2>(mix(c, albedo, detail), bumped);
}

// The sky seen along unit `dir`: hazy and pale at the horizon, deeper
// overhead, with a glow around the sun. `disc` adds the sun itself.
fn sky_along(dir: vec3<f32>, disc: f32) -> vec3<f32> {
    let up = clamp(dir.y, 0.0, 1.0);
    let horizon = mix(g.sky.rgb, vec3<f32>(1.0, 0.98, 0.95), 0.25);
    let zenith = g.sky.rgb * vec3<f32>(0.55, 0.72, 1.0);
    var c = mix(horizon, zenith, sqrt(up));
    let s = max(dot(dir, g.sun.xyz), 0.0);
    c += SUN_COLOR * (0.35 * pow(s, 10.0) + disc * 30.0 * smoothstep(0.9995, 0.9998, s));
    return c;
}

// Light a surface of `id` with shading normal `n`; `geo` is the true
// surface normal, which decides what the shadow map and the highlight see.
// `ao` darkens the light that comes from everywhere.
fn light(id: u32, albedo: vec3<f32>, n: vec3<f32>, geo: vec3<f32>, world: vec3<f32>, ao: f32) -> vec3<f32> {
    let shine = gloss(id);
    let lit = sunlight(world, geo) * select(0.0, 1.0, dot(geo, g.sun.xyz) > -0.2);
    let ndl = dot(n, g.sun.xyz);
    // Leaves let light through: the far side of a crown still glows.
    let wrap = select(0.0, 0.45, id == FOLIAGE);
    let diffuse = max((ndl + wrap) / (1.0 + wrap), 0.0);
    let sun = diffuse * lit * SUN_COLOR * SUN_POWER;
    let hemi = mix(g.ground.rgb * 0.45, g.sky.rgb, n.y * 0.5 + 0.5) * SKY_POWER * ao;
    let v = normalize(g.eye.xyz - world);
    let half_dir = normalize(g.sun.xyz + v);
    let fresnel = 0.04 + 0.96 * pow(1.0 - max(dot(n, v), 0.0), 5.0);
    let highlight = shine.x * (0.5 + fresnel) * pow(max(dot(n, half_dir), 0.0), shine.y) * lit * SUN_COLOR * SUN_POWER;
    // Glancing surfaces pick up a little sky.
    let sheen = shine.x * fresnel * sky_along(reflect(-v, n), 0.0) * 0.5 * ao;
    return albedo * (hemi + sun) + highlight + sheen;
}

// Water: deep and dark looking down into it, the sky mirrored at a slant,
// rippling with `g.clock`.
fn water(base: vec3<f32>, world: vec3<f32>, ao: f32) -> vec3<f32> {
    let t = g.clock.x;
    let p = world.xz;
    let e = 0.05;
    let a = vec2<f32>(0.6, 0.35) * t;
    let b = vec2<f32>(-0.4, 0.55) * t;
    let r0 = fbm(p * 1.7 + a) + 0.5 * noise(p * 5.3 + b);
    let rx = fbm((p + vec2<f32>(e, 0.0)) * 1.7 + a) + 0.5 * noise((p + vec2<f32>(e, 0.0)) * 5.3 + b);
    let rz = fbm((p + vec2<f32>(0.0, e)) * 1.7 + a) + 0.5 * noise((p + vec2<f32>(0.0, e)) * 5.3 + b);
    let n = normalize(vec3<f32>(-(rx - r0) / e * 0.06, 1.0, -(rz - r0) / e * 0.06));
    let v = normalize(g.eye.xyz - world);
    let fresnel = 0.03 + 0.97 * pow(1.0 - max(dot(n, v), 0.0), 5.0);
    let lit = sunlight(world, vec3<f32>(0.0, 1.0, 0.0));
    let deep = base * 0.45 * (g.sky.rgb * SKY_POWER * ao + SUN_COLOR * SUN_POWER * 0.25 * lit);
    let mirror = sky_along(reflect(-v, n), 0.0);
    let glint = pow(max(dot(n, normalize(g.sun.xyz + v)), 0.0), 300.0) * 6.0 * lit * SUN_COLOR;
    return mix(deep, mirror, clamp(fresnel * 0.9 + 0.08, 0.0, 1.0)) + glint;
}

// How much of the sky reaches a point `y` above the ground: corners where
// things meet the ground are darker. The ground itself passes `y` large.
fn contact(y: f32) -> f32 {
    return mix(0.45, 1.0, smoothstep(0.0, 0.8, y));
}

// Lights a patterned surface: the shared tail of every fragment stage.
// `ao` darkens its ambient light.
fn shade(in: Lit, base: vec3<f32>, ao: f32) -> vec4<f32> {
    // How much surface one pixel covers. Taken before any branch, where
    // derivatives are defined.
    let footprint = length(fwidth(in.local));
    let rot = mat3x3<f32>(in.r0, in.r1, in.r2);
    let local_n = normalize(in.local_n);
    let geo = normalize(rot * local_n);
    // fwidth sums both screen axes, so a pixel spans about half the footprint.
    let detail = 1.0 - smoothstep(1.0, 3.0, footprint / feature(in.material));
    if in.material == GLOW {
        let f = smoothstep(g.fog.x, g.fog.y, distance(in.world, g.eye.xyz)) * GLOW_FOG;
        let c = mix(base * GLOW_GAIN, fog_color(in.world, f), f);
        return vec4<f32>(output(c), 1.0);
    }
    if in.material == WATER && geo.y > 0.5 {
        return vec4<f32>(finish(water(base, in.world, ao), in.world), 1.0);
    }
    var albedo = base;
    var n = geo;
    if in.material != PLAIN {
        let s = surface(in.material, base, in.local, local_n, footprint, detail);
        albedo = s[0];
        n = normalize(rot * s[1]);
    }
    // Underneath and inside a crown of leaves, less sky gets in.
    let under = select(1.0, 0.55 + 0.45 * (n.y * 0.5 + 0.5), in.material == FOLIAGE);
    let c = light(in.material, albedo, n, geo, in.world, ao * under);
    return vec4<f32>(finish(c, in.world), 1.0);
}

// Scene light as the target takes it: as is into an HDR target, which the
// post pass tone maps; otherwise tone mapped here, then sRGB encoded if the
// target does not do it.
fn output(c: vec3<f32>) -> vec3<f32> {
    if g.fog.w > 0.5 {
        return c;
    }
    let t = tonemap(grade(c, g.grade[0], g.grade[1]));
    return select(t, encode(t), g.fog.z > 0.5);
}


// The haze far things fade into: the sky at the horizon behind them.
// The haze at fog depth `f`: near the horizon's colour while thin, and the
// very sky behind once total, so what lies past the fog's end can be left
// out without a seam.
fn fog_color(world: vec3<f32>, f: f32) -> vec3<f32> {
    let d = world - g.eye.xyz;
    let lift = mix(0.3, 1.0, f);
    let flat = normalize(vec3<f32>(d.x, max(d.y, 0.0) * lift, d.z) + vec3<f32>(0.0, 1e-4, 0.0));
    return sky_along(flat, 0.0);
}

fn finish(c: vec3<f32>, world: vec3<f32>) -> vec3<f32> {
    let f = smoothstep(g.fog.x, g.fog.y, distance(world, g.eye.xyz));
    return output(mix(c, fog_color(world, f), f));
}

@fragment
fn fs_lit(in: Lit) -> @location(0) vec4<f32> {
    return shade(in, in.color, contact(in.world.y));
}

// The typical linear luminance of a dyed texel: texels this bright take the
// player's colour as is, darker folds a darker shade of it. The bake scales
// every dyed region to it (`DYE_LUMA` in `examples/bake_figures.rs`).
const DYE_LUMA: f32 = 0.05;

// The figure's texture, dyed the player's colour as far as its alpha says:
// clothes and hair. Skin keeps its own.
@fragment
fn fs_figure(in: Lit) -> @location(0) vec4<f32> {
    let texel = textureSample(albedo, albedo_sampler, in.uv);
    let luma = dot(texel.rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
    let dyed = in.color * clamp(luma / DYE_LUMA, 0.0, 1.5);
    return shade(in, mix(texel.rgb, dyed, texel.a), contact(in.world.y + 0.3));
}

// A model's texture, cut out by its alpha. Leaves are single cards seen
// from both sides, but their normals point out from the crown, not off
// the card, so both faces keep them: the crown shades as one round mass.
@fragment
fn fs_model(in: Lit) -> @location(0) vec4<f32> {
    let texel = textureSample(model_albedo, model_sampler, in.uv, in.layer);
    if texel.a < CUTOUT {
        discard;
    }
    return shade(in, texel.rgb * in.color, contact(in.world.y));
}

// Plain ground gets faint 2 u checks, so motion over it reads.
@fragment
fn fs_ground(in: Lit) -> @location(0) vec4<f32> {
    let cell = floor(in.world.xz / 2.0);
    let odd = abs(cell.x + cell.y) % 2.0;
    let checks = select(1.0, 1.0 - 0.06 * odd, in.material == PLAIN);
    return shade(in, in.color * checks, 1.0);
}

struct Sky {
    @builtin(position) clip: vec4<f32>,
    @location(0) ndc: vec2<f32>,
};

// One triangle over the whole screen, at the far plane.
@vertex
fn vs_sky(@builtin(vertex_index) i: u32) -> Sky {
    let xy = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u)) * 2.0 - 1.0;
    var out: Sky;
    out.clip = vec4<f32>(xy, 0.0, 1.0);
    out.ndc = xy;
    return out;
}

@fragment
fn fs_sky(in: Sky) -> @location(0) vec4<f32> {
    let p = g.inv_view_proj * vec4<f32>(in.ndc, 0.5, 1.0);
    let dir = normalize(p.xyz / p.w - g.eye.xyz);
    return vec4<f32>(output(sky_along(dir, 1.0)), 1.0);
}

struct Fan {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) color: vec4<f32>,
    @location(2) r: f32,
};

// `fan` is (fraction across the arc, fraction out along the radius).
@vertex
fn vs_wedge(
    @location(0) fan: vec2<f32>,
    @location(1) center_yaw: vec4<f32>,
    @location(2) half_radius: vec4<f32>,
    @location(3) color: vec4<f32>,
) -> Fan {
    let a = center_yaw.w + (fan.x * 2.0 - 1.0) * half_radius.x;
    let out_dir = vec3<f32>(sin(a), 0.0, cos(a));
    let world = center_yaw.xyz + out_dir * fan.y * half_radius.y + vec3<f32>(0.0, WEDGE_LIFT, 0.0);
    var out: Fan;
    out.clip = g.view_proj * vec4<f32>(world, 1.0);
    out.world = world;
    out.color = color;
    out.r = fan.y;
    return out;
}

// A wedge's colour and opacity. A marking, not a surface: fogged but not
// tone mapped, so it keeps its exact colour up close. Stronger toward the
// rim, so the reach reads at a glance.
fn marking(in: Fan) -> vec4<f32> {
    let alpha = in.color.a * mix(0.8, 1.0, in.r * in.r);
    let f = smoothstep(g.fog.x, g.fog.y, distance(in.world, g.eye.xyz));
    // The fog is scene light; the marking is display colour.
    let haze = tonemap(grade(fog_color(in.world, f), g.grade[0], g.grade[1]));
    return vec4<f32>(mix(in.color.rgb, haze, f), alpha);
}

// Straight onto an output that the scene is tone mapped into.
@fragment
fn fs_wedge(in: Fan) -> @location(0) vec4<f32> {
    let m = marking(in);
    return vec4<f32>(select(m.rgb, encode(m.rgb), g.fog.z > 0.5), m.a);
}

// Into the overlay the post pass lays over the tone-mapped scene,
// premultiplied, in a pass after the scene's.
@fragment
fn fs_wedge_overlay(in: Fan) -> @location(0) vec4<f32> {
    let m = marking(in);
    return vec4<f32>(m.rgb * m.a, m.a);
}
