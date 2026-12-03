// The tone curve, shared by the scene shader (when it draws straight to the
// output) and the post pass (when the scene goes to an HDR target first).
// Both shaders are this file followed by their own.

const EXPOSURE: f32 = 0.8;

// Filmic tone mapping (Narkowicz's fit of ACES): highlights roll off
// instead of clipping, and shade keeps its colour.
fn tonemap(c: vec3<f32>) -> vec3<f32> {
    let x = c * EXPOSURE;
    return clamp((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14), vec3<f32>(0.0), vec3<f32>(1.0));
}

const LUMA: vec3<f32> = vec3<f32>(0.2126, 0.7152, 0.0722);

// A map's colour grade, on scene light before tone mapping (`Grade` in
// draw.rs): `gain_sat` is the per-channel gain then saturation,
// `shade_contrast` the shadow tint then contrast about mid-grey.
fn grade(c: vec3<f32>, gain_sat: vec4<f32>, shade_contrast: vec4<f32>) -> vec3<f32> {
    var x = max(c * gain_sat.rgb, vec3<f32>(0.0));
    x = max(mix(vec3<f32>(dot(x, LUMA)), x, gain_sat.w), vec3<f32>(0.0));
    x = 0.18 * pow(max(x, vec3<f32>(1e-6)) / 0.18, vec3<f32>(shade_contrast.w));
    let shade = 1.0 - smoothstep(0.0, 0.18, dot(x, LUMA));
    return x * mix(vec3<f32>(1.0), shade_contrast.rgb, shade);
}

fn encode(c: vec3<f32>) -> vec3<f32> {
    let hi = 1.055 * pow(c, vec3<f32>(1.0 / 2.4)) - 0.055;
    return select(hi, c * 12.92, c <= vec3<f32>(0.0031308));
}

fn decode(c: vec3<f32>) -> vec3<f32> {
    let hi = pow((c + 0.055) / 1.055, vec3<f32>(2.4));
    return select(hi, c / 12.92, c <= vec3<f32>(0.04045));
}
