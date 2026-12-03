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

fn encode(c: vec3<f32>) -> vec3<f32> {
    let hi = 1.055 * pow(c, vec3<f32>(1.0 / 2.4)) - 0.055;
    return select(hi, c * 12.92, c <= vec3<f32>(0.0031308));
}

fn decode(c: vec3<f32>) -> vec3<f32> {
    let hi = pow((c + 0.055) / 1.055, vec3<f32>(2.4));
    return select(hi, c / 12.92, c <= vec3<f32>(0.04045));
}
