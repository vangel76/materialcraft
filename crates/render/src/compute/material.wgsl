struct Settings {
    size: vec4<u32>, // Width, height, output precision, output channels
    inputs: vec4<u32>, // Gray float = 1, RGBA float = 2, packed RGBA = 3
    operation: vec4<u32>,
    parameters: vec4<u32>,
};

@group(0) @binding(0) var<uniform> settings: Settings;
@group(0) @binding(1) var<storage, read> a: array<u32>;
@group(0) @binding(2) var<storage, read> b: array<u32>;
@group(0) @binding(3) var<storage, read> mask: array<u32>;
@group(0) @binding(4) var<storage, read_write> destination: array<u32>;
@group(0) @binding(5) var<storage, read> unorm16: array<f32>;

fn unpack_words(lo: u32, hi: u32) -> vec4<f32> {
    return vec4<f32>(unorm16[lo & 65535u], unorm16[lo >> 16u], unorm16[hi & 65535u], unorm16[hi >> 16u]);
}

fn first(i: u32) -> vec4<f32> {
    switch settings.inputs.x {
        case 0u: { return vec4<f32>(0.0); }
        case 1u: { return vec4<f32>(vec3<f32>(bitcast<f32>(a[i])), 1.0); }
        case 3u: { return unpack_words(a[2u * i], a[2u * i + 1u]); }
        default: { return bitcast<vec4<f32>>(vec4<u32>(a[4u * i], a[4u * i + 1u], a[4u * i + 2u], a[4u * i + 3u])); }
    }
}

fn second(i: u32) -> vec4<f32> {
    switch settings.inputs.y {
        case 0u: { return vec4<f32>(0.0); }
        case 1u: { return vec4<f32>(vec3<f32>(bitcast<f32>(b[i])), 1.0); }
        case 3u: { return unpack_words(b[2u * i], b[2u * i + 1u]); }
        default: { return bitcast<vec4<f32>>(vec4<u32>(b[4u * i], b[4u * i + 1u], b[4u * i + 2u], b[4u * i + 3u])); }
    }
}

fn blend_pixel(i: u32) -> vec4<f32> {
    let mode = settings.operation.y;
    let use_alpha = settings.operation.z != 0u;
    let ignore_source_alpha = settings.operation.w != 0u;
    let fg = first(i);
    let bg = second(i);
    var coverage = 1.0;
    if settings.inputs.z != 0u { coverage = bitcast<f32>(mask[i]); }
    if mode == 7u || mode == 3u || !ignore_source_alpha { coverage = 1.0 - (1.0 - coverage); }
    let opacity = bitcast<f32>(settings.parameters.x) * coverage;
    if mode == 7u {
        return fma(bg, vec4<f32>(1.0 - opacity), fg * opacity);
    }

    var mixed = fg.rgb;
    switch mode {
        case 1u: { mixed = bg.rgb + fg.rgb; }
        case 2u: { mixed = bg.rgb - fg.rgb; }
        case 3u: { mixed = fma(bg.rgb, fg.rgb, vec3<f32>(0.0)); }
        default: {}
    }
    if ignore_source_alpha && mode != 3u {
        let t = opacity * fg.a;
        let alpha = select(bg.a, bg.a * (1.0 - t) + t, use_alpha);
        return vec4<f32>(bg.rgb * (1.0 - opacity) + mixed * opacity, alpha);
    }
    let alpha = select(1.0 - (1.0 - fg.a), 1.0, ignore_source_alpha);
    let source_weight = alpha * opacity;
    let background_weight = fma(-alpha, opacity, 1.0);
    let color = fma(bg.rgb, vec3<f32>(background_weight), mixed * source_weight);
    return vec4<f32>(color, select(bg.a, fma(1.0 - bg.a, fg.a * opacity, bg.a), use_alpha));
}

fn gradient_pixel(i: u32) -> vec4<f32> {
    let width = settings.parameters.x;
    let gray = bitcast<f32>(a[i]);
    let uv = (clamp(gray, 0.0, 1.0) * f32(width - 1u) + 0.5) / f32(width);
    let tap = axis(uv, width, false);
    let left = vec4<u32>(second(tap.x) * 65535.0 + 0.5);
    let right = vec4<u32>(second(tap.y) * 65535.0 + 0.5);
    let levels = (left * (256u - tap.z) + right * tap.z + 128u) / 256u;
    return vec4<f32>(unorm16[levels.x], unorm16[levels.y], unorm16[levels.z], unorm16[levels.w]);
}

fn normal_pixel(pos: vec2<u32>, i: u32) -> vec4<f32> {
    let w = settings.size.x;
    let h = settings.size.y;
    let tile = settings.operation.z != 0u;
    let previous_x = select(pos.x - 1u, select(0u, w - 1u, tile), pos.x == 0u);
    let previous_y = select(pos.y - 1u, select(0u, h - 1u, tile), pos.y == 0u);
    let height = bitcast<f32>(a[i]);
    let intensity = bitcast<f32>(settings.parameters.x);
    let nx = -(height - bitcast<f32>(a[pos.y * w + previous_x])) * intensity;
    let ny = (height - bitcast<f32>(a[previous_y * w + pos.x])) * intensity;
    let length = sqrt(nx * nx + ny * ny + 1.0);
    let y = select(ny, -ny, settings.operation.y != 0u);
    return vec4<f32>(vec3<f32>(nx, y, 1.0) / length * 0.5 + 0.5, select(1.0, height, settings.operation.w != 0u));
}

@compute @workgroup_size(8, 8)
fn material(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= settings.size.xy) { return; }
    let i = id.y * settings.size.x + id.x;
    var pixel: vec4<f32>;
    switch settings.operation.x {
        case 0u: { pixel = blend_pixel(i); }
        case 1u: { pixel = gradient_pixel(i); }
        case 2u: { pixel = normal_pixel(id.xy, i); }
        case 3u: { pixel = levels_pixel(i); }
        case 5u: { pixel = grayscale_pixel(i); }
        case 6u: { pixel = shuffle_pixel(i); }
        case 7u: { pixel = sharpen_pixel(id.xy, i); }
        case 8u: { pixel = hsl_pixel(i); }
        case 9u: { pixel = material_warp_pixel(id.xy, i); }
        default: { pixel = bitcast<vec4<f32>>(settings.parameters); }
    }
    let maximum = settings.size.z;
    if settings.size.w == 1u {
        destination[i] = bitcast<u32>(store_channel(pixel.x, maximum));
    } else {
        let r = store_code(pixel.r, maximum);
        let g = store_code(pixel.g, maximum);
        let b = store_code(pixel.b, maximum);
        let a = store_code(pixel.a, maximum);
        destination[2u * i] = r | (g << 16u);
        destination[2u * i + 1u] = b | (a << 16u);
    }
}
