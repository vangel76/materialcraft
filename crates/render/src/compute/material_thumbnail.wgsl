@group(0) @binding(0) var<uniform> size: vec4<u32>; // Width, height, thumbnail side, color flag
@group(0) @binding(1) var<storage, read> source: array<u32>;
@group(0) @binding(2) var<storage, read_write> picture: array<u32>;

fn sample_pixel(x: u32, y: u32) -> vec4<f32> {
    let i = y * size.x + x;
    if size.w == 0u {
        return vec4<f32>(vec3<f32>(bitcast<f32>(source[i])), 1.0);
    }
    let lo = source[2u * i];
    let hi = source[2u * i + 1u];
    return vec4<f32>(f32(lo & 65535u), f32(lo >> 16u), f32(hi & 65535u), f32(hi >> 16u)) / 65535.0;
}

fn wrap(i: i32, extent: u32) -> u32 {
    let n = i32(extent);
    return u32((i % n + n) % n);
}

fn thumbnail_pixel(pos: vec2<u32>) -> vec4<f32> {
    let side = size.z;
    if all(size.xy % side == vec2<u32>(0u)) {
        let block = size.xy / side;
        let start = pos * block;
        var total = vec4<f32>(0.0);
        for (var y = 0u; y < block.y; y++) {
            for (var x = 0u; x < block.x; x++) {
                total += sample_pixel(start.x + x, start.y + y);
            }
        }
        return total / f32(block.x * block.y);
    }
    let p = (vec2<f32>(pos) + 0.5) * (1.0 / f32(side)) * vec2<f32>(size.xy) - 0.5;
    let corner = vec2<i32>(floor(p));
    let t = fract(p);
    let x = vec2<u32>(wrap(corner.x, size.x), wrap(corner.x + 1, size.x));
    let y = vec2<u32>(wrap(corner.y, size.y), wrap(corner.y + 1, size.y));
    let upper = mix(sample_pixel(x.x, y.x), sample_pixel(x.y, y.x), t.x);
    let lower = mix(sample_pixel(x.x, y.y), sample_pixel(x.y, y.y), t.x);
    return mix(upper, lower, t.y);
}

@compute @workgroup_size(8, 8)
fn thumbnail(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= vec2<u32>(size.z)) { return; }
    let rgba = vec4<u32>(clamp(thumbnail_pixel(id.xy), vec4<f32>(0.0), vec4<f32>(1.0)) * 255.0 + 0.5);
    picture[id.y * size.z + id.x] = rgba.r | (rgba.g << 8u) | (rgba.b << 16u) | (rgba.a << 24u);
}
