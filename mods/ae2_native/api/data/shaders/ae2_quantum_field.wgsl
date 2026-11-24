// AE2 Quantum Link Chamber & Spatial Pylon Field Shimmer WGSL Shader with reversed-Z depth test (wgpu 30.0.1).
struct QuantumUniforms {
    params0: vec4<f32>, // [time_sec, phase, intensity, mode]
    params1: vec4<f32>, // [clip_z, color_w, color_h, 0.0]
};

@group(0) @binding(0)
var<uniform> u: QuantumUniforms;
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
    let centered = in.uv - vec2<f32>(0.5, 0.5);
    let r = length(centered) * 2.0;
    let swirl = sin(r * 12.0 - u.params0.x * 4.0 + u.params0.y) * 0.5 + 0.5;
    let ring = smoothstep(0.98, 0.35, r);
    let fluix = vec3<f32>(0.42, 0.34, 0.96);
    let spatial = vec3<f32>(0.24, 0.82, 0.95);
    let col = mix(fluix, spatial, clamp(u.params0.w, 0.0, 1.0)) * (0.65 + 0.35 * swirl);
    let alpha = ring * clamp(u.params0.z, 0.0, 1.0) * (0.18 + 0.22 * swirl);
    return vec4<f32>(col, alpha);
}
