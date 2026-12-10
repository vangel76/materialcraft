struct Settings {
    width: u32,
    height: u32,
    maximum: u32,
    background: f32,
}

struct Stamp {
    bounds: vec4<u32>,
    u_tint: vec4<f32>,
    v_add: vec4<f32>,
}

@group(0) @binding(0) var<uniform> settings: Settings;
@group(0) @binding(1) var<storage, read> stamps: array<Stamp>;
@group(0) @binding(2) var<storage, read> bins: array<u32>;
@group(0) @binding(3) var<storage, read_write> output: array<f32>;
@group(0) @binding(4) var<storage, read> unorm16: array<f32>;

@compute @workgroup_size(8, 8)
fn cook_fx_map(@builtin(global_invocation_id) id: vec3<u32>, @builtin(workgroup_id) workgroup: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    if id.x >= settings.width || id.y >= settings.height {
        return;
    }
    let tile = workgroup.y * groups.x + workgroup.x;
    var result = settings.background;
    for (var i = bins[tile]; i < bins[tile + 1u]; i++) {
        let stamp = stamps[bins[i]];
        if any(id.xy < stamp.bounds.xy) || any(id.xy >= stamp.bounds.zw) {
            continue;
        }
        let offset = vec2<f32>(id.xy - stamp.bounds.xy);
        let u = fma(offset.x, stamp.u_tint.x, fma(offset.y, stamp.u_tint.y, stamp.u_tint.z));
        let v = fma(offset.x, stamp.v_add.x, fma(offset.y, stamp.v_add.y, stamp.v_add.z));
        let radius = max(abs(u), abs(v));
        if radius > 1.0 {
            continue;
        }
        let value = (1.0 - radius) * stamp.u_tint.w;
        if bitcast<u32>(stamp.v_add.w) != 0u {
            result += value;
        } else {
            result = max(result, value);
        }
    }
    output[id.y * settings.width + id.x] = store_channel(result, settings.maximum);
}
