// AE2 Emissive Controller & Smart Channel Rim Shader with reversed-Z depth occlusion test (wgpu 30.0.1).
struct Ae2Uniforms {
    params0: vec4<f32>, // [time_sec, tint_r, tint_g, tint_b]
    params1: vec4<f32>, // [clip_z, color_w, color_h, 0.0]
};

@group(0) @binding(0)
var<uniform> u: Ae2Uniforms;
@group(0) @binding(1)
var depth_tex: texture_depth_2d;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) idx: u32) -> VsOut {
    var out: VsOut;
    let uv = vec2<f32>(f32((idx << 1u) & 2u), f32(idx & 2u));
    out.pos = vec4<f32>(uv * 2.0 - vec2<f32>(1.0, 1.0), 0.0, 1.0);
    out.uv = uv;
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let dims = vec2<i32>(textureDimensions(depth_tex));
    if (dims.x > 0 && dims.y > 0 && u.params1.y > 0.0 && u.params1.z > 0.0) {
        let sx = clamp(i32(in.pos.x * f32(dims.x) / u.params1.y), 0, dims.x - 1);
        let sy = clamp(i32(in.pos.y * f32(dims.y) / u.params1.z), 0, dims.y - 1);
        let scene_depth = textureLoad(depth_tex, vec2<i32>(sx, sy), 0);
        if (u.params1.x < scene_depth) {
            discard;
        }
    }
    let phase = fract(in.uv.x * 0.5 + in.uv.y * 0.5 + u.params0.x * 0.35);
    let wave = 0.65 + 0.35 * sin(phase * 6.28318);
    let edge = 1.0 - smoothstep(
        0.02,
        0.22,
        min(min(in.uv.x, 1.0 - in.uv.x), min(in.uv.y, 1.0 - in.uv.y)),
    );
    let base = vec3<f32>(u.params0.y, u.params0.z, u.params0.w) * wave;
    let alpha = clamp(edge * 0.28 + 0.06 * wave, 0.0, 0.45);
    return vec4<f32>(base, alpha);
}
