struct Settings {
    // Source width and height, sample grid width and height
    size: vec4<u32>,
    channels: u32,
}
@group(0) @binding(0) var<uniform> settings: Settings;
@group(0) @binding(1) var<storage, read> source: array<u32>;
@group(0) @binding(2) var<storage, read_write> bins: array<atomic<u32>>;

fn code_bin(code: u32) -> u32 {
    return (code * 255u + 32767u) / 65535u;
}

@compute @workgroup_size(8, 8)
fn histogram(@builtin(global_invocation_id) id: vec3<u32>) {
    let grid = settings.size.zw;
    if any(id.xy >= grid) { return; }
    let pixel = ((id.xy * 2u + 1u) * settings.size.xy) / (grid * 2u);
    let i = pixel.y * settings.size.x + pixel.x;
    if settings.channels == 1u {
        let gray = u32(clamp(bitcast<f32>(source[i]), 0.0, 1.0) * 255.0 + 0.5);
        atomicAdd(&bins[gray], 1u);
    } else {
        let rg = source[2u * i];
        let ba = source[2u * i + 1u];
        atomicAdd(&bins[code_bin(rg & 65535u)], 1u);
        atomicAdd(&bins[256u + code_bin(rg >> 16u)], 1u);
        atomicAdd(&bins[512u + code_bin(ba & 65535u)], 1u);
    }
}
