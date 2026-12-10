struct Settings {
    width: u32,
    height: u32,
    maximum: u32,
    background: f32,
    src_width: u32,
    src_height: u32,
    tiling: u32,
    resize_maximum: u32,
}

struct Stamp {
    bounds: vec4<u32>,
    u_tint: vec4<f32>,
    v_add: vec4<f32>,
    shape: vec4<u32>,
}

@group(0) @binding(0) var<uniform> settings: Settings;
@group(0) @binding(1) var<storage, read> stamps: array<Stamp>;
@group(0) @binding(2) var<storage, read> bins: array<u32>;
@group(0) @binding(3) var<storage, read_write> output: array<f32>;
@group(0) @binding(4) var<storage, read> unorm16: array<f32>;

@group(0) @binding(5) var<storage, read> source: array<f32>;

fn source_level(x: u32, y: u32) -> u32 {
    let scaled = source[y * settings.src_width + x] * 65535.0;
    let whole = u32(scaled);
    return whole + u32(scaled - f32(whole) >= 0.5);
}

fn background(pixel: vec2<u32>) -> f32 {
    if settings.src_width == 0u {
        return settings.background;
    }
    if settings.src_width == settings.width && settings.src_height == settings.height {
        return source[pixel.y * settings.src_width + pixel.x];
    }
    let uv = (vec2<f32>(pixel) + 0.5) / vec2<f32>(f32(settings.width), f32(settings.height));
    let x = axis(uv.x, settings.src_width, (settings.tiling & 1u) != 0u);
    let y = axis(uv.y, settings.src_height, (settings.tiling & 2u) != 0u);
    let diagonal = (x.z * y.z + 128u) >> 8u;
    let bottom = y.z - diagonal;
    let sum = source_level(x.x, y.x) * (256u - x.z - bottom) + source_level(x.y, y.x) * (x.z - diagonal)
        + source_level(x.x, y.y) * bottom + source_level(x.y, y.y) * diagonal;
    let sampled = unorm16[(sum + 128u) >> 8u];
    return store_channel(sampled, settings.resize_maximum);
}

@compute @workgroup_size(8, 8)
fn cook_fx_map(@builtin(global_invocation_id) id: vec3<u32>, @builtin(workgroup_id) group_id: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    if id.x >= settings.width || id.y >= settings.height {
        return;
    }
    let tile = group_id.y * groups.x + group_id.x;
    var result = background(id.xy);
    for (var i = bins[tile]; i < bins[tile + 1u]; i++) {
        let stamp = stamps[bins[i]];
        if any(id.xy < stamp.bounds.xy) || any(id.xy >= stamp.bounds.zw) {
            continue;
        }
        let offset = vec2<f32>(id.xy - stamp.bounds.xy);
        let local = vec2<f32>(
            fma(offset.x, stamp.u_tint.x, fma(offset.y, stamp.u_tint.y, stamp.u_tint.z)),
            fma(offset.x, stamp.v_add.x, fma(offset.y, stamp.v_add.y, stamp.v_add.z))
        );
        let aligned = (stamp.shape.w & 1u) != 0u;
        if !aligned && any(abs(local) > vec2<f32>(1.0)) {
            continue;
        }
        // Aligned stamp bounds have already been clipped using CPU sampling coordinates
        let uv = clamp(local, vec2<f32>(-1.0), vec2<f32>(1.0));
        let pattern = stamp.shape.x;
        let radius_squared = fma(uv.y, uv.y, uv.x * uv.x);
        if circular_shape(pattern) && radius_squared > 1.0 {
            continue;
        }
        let variation = bitcast<f32>(stamp.shape.y);
        let half_bell_span = stamp.shape.w >> 1u;
        var positive_u = uv.x > 0.0;
        if half_bell_span != 0u {
            let column = id.x - stamp.bounds.x;
            let row = id.y - stamp.bounds.y;
            let start = bins[groups.x * groups.y] + half_bell_span - 1u;
            let span = bins[start + row * 2u + (column & 1u)];
            positive_u = (column >> 1u) >= (span & 65535u) && (column >> 1u) < (span >> 16u);
        }
        let coverage = shape_coverage(pattern, uv.x, uv.y, radius_squared, variation, bitcast<f32>(stamp.shape.z), positive_u);
        var value = coverage * stamp.u_tint.w;
        if pattern == 17u || pattern == 18u {
            value = fma(coverage, stamp.u_tint.w, variation);
        }
        if stamp.v_add.w != 0.0 {
            result += value;
        } else {
            result = max(result, value);
        }
    }
    output[id.y * settings.width + id.x] = store_channel(result, settings.maximum);
}
