fn levels_pixel(i: u32) -> vec4<f32> {
    let code = vec4<u32>(first(i) * 65535.0 + 0.5);
    if settings.size.w == 1u {
        return vec4<f32>(bitcast<f32>(b[code.x]));
    }
    let offsets = code * 4u + vec4<u32>(0u, 1u, 2u, 3u);
    return bitcast<vec4<f32>>(vec4<u32>(b[offsets.x], b[offsets.y], b[offsets.z], b[offsets.w]));
}

fn grayscale_pixel(i: u32) -> vec4<f32> {
    let p = first(i);
    let weights = bitcast<vec4<f32>>(settings.parameters);
    let weighted = fma(p.w, weights.w, fma(p.z, weights.z, fma(p.y, weights.y, fma(p.x, weights.x, 0.0))));
    if settings.operation.y != 0u {
        let matte = bitcast<f32>(settings.operation.z);
        return vec4<f32>(fma(matte - weighted, 1.0 - p.a, weighted));
    }
    return vec4<f32>(weighted);
}

fn shuffle_pixel(i: u32) -> vec4<f32> {
    let left = first(i);
    let right = second(i);
    var result: vec4<f32>;
    for (var channel = 0u; channel < 4u; channel++) {
        let selector = settings.parameters[channel];
        if selector < 4u && settings.inputs.x == 1u {
            result[channel] = left.x;
        } else if selector >= 4u && settings.inputs.y == 1u {
            result[channel] = right.x;
        } else if (selector & 4u) == 0u {
            result[channel] = left[selector & 3u];
        } else {
            result[channel] = right[selector & 3u];
        }
    }
    return result;
}

fn sharpen_pixel(pos: vec2<u32>, i: u32) -> vec4<f32> {
    let w = settings.size.x;
    let h = settings.size.y;
    let repeat = settings.operation.yz != vec2<u32>(0u);
    let left = select(pos.x - 1u, select(0u, w - 1u, repeat.x), pos.x == 0u);
    let right = select(pos.x + 1u, select(w - 1u, 0u, repeat.x), pos.x == w - 1u);
    let top = select(pos.y - 1u, select(0u, h - 1u, repeat.y), pos.y == 0u);
    let bottom = select(pos.y + 1u, select(h - 1u, 0u, repeat.y), pos.y == h - 1u);
    let weights = bitcast<vec4<f32>>(settings.parameters);
    let horizontal = vec4<f32>(-weights.x);
    let vertical = vec4<f32>(-weights.y);
    let sum = fma(first(i), vec4<f32>(weights.z), horizontal * first(pos.y * w + left));
    let across = fma(first(pos.y * w + right), horizontal, sum);
    let down = fma(first(top * w + pos.x), vertical, across);
    return fma(first(bottom * w + pos.x), vertical, down);
}

fn square_fraction(fraction: u32) -> u32 {
    var square = 0u;
    for (var bit = 1u; bit <= 7u; bit++) {
        if (fraction & (1u << (16u - bit))) != 0u {
            let width = 16u - 2u * bit;
            square += (1u << (width - 1u)) + ((fraction >> bit) & ((1u << width) - 1u));
        }
    }
    return square;
}

// Split a signed product into base-32768 words so no intermediate needs 64-bit WGSL integers.
fn reciprocal_product(coefficient: i32, fraction: u32) -> vec2<i32> {
    let low = (coefficient & 32767) * i32(fraction);
    return vec2<i32>((coefficient >> 15u) * i32(fraction) + (low >> 15u), low & 32767);
}

fn material_reciprocal(value: f32) -> f32 {
    let bits = bitcast<u32>(value);
    let exponent = (bits >> 23u) & 255u;
    let bin = ((bits >> 16u) & 127u) * 3u;
    let fraction = bits & 65535u;
    let constant = bitcast<i32>(b[bin]);
    let slope = reciprocal_product(bitcast<i32>(b[bin + 1u]), fraction);
    let curve = reciprocal_product(bitcast<i32>(b[bin + 2u]), square_fraction(fraction));
    let low = ((constant & 3) << 13u) + slope.y + curve.y + 18407;
    let significand = (constant >> 2u) + slope.x + curve.x + (low >> 15u);
    return bitcast<f32>(((252u - exponent) << 23u) + u32(significand));
}

fn hsl_chroma_range(lightness: f32) -> f32 {
    return 1.0 - abs(2.0 * lightness - 1.0);
}

fn hsl_pixel(i: u32) -> vec4<f32> {
    let input_pixel = first(i);
    let pixel = input_pixel.rgb * material_reciprocal(1.0);
    let low = min(min(pixel.r, pixel.g), pixel.b);
    let high = max(max(pixel.r, pixel.g), pixel.b);
    let chroma = high - low;
    let lightness = (low + high) * 0.5;
    let shifts = bitcast<vec4<f32>>(settings.parameters).xyz;
    let epsilon = 1.0 / 4096.0;
    var saturation = shifts.y;
    if chroma != 0.0 {
        saturation = fma(chroma, material_reciprocal(hsl_chroma_range(lightness) + epsilon), shifts.y);
    }
    let s = clamp(saturation, 0.0, 1.0);
    let l = clamp(lightness + shifts.z, 0.0, 1.0);
    var ordered = vec3<f32>(pixel.g, pixel.r, 1.0);
    if low == pixel.r {
        ordered = vec3<f32>(pixel.b, pixel.g, 3.0);
    } else if low == pixel.g {
        ordered = vec3<f32>(pixel.r, pixel.b, 5.0);
    }
    let difference = ordered.x - (ordered.y + 3.0 * epsilon);
    let sextants = fma(difference, material_reciprocal(chroma + epsilon), ordered.z) + shifts.x;
    let sixth = 1.0 / 6.0;
    let hue = fma(sextants, sixth, -floor(sextants * sixth));
    let upper = fma(s, 0.5 * hsl_chroma_range(l), l);
    let lower = 2.0 * l - upper;
    let weights = vec3<f32>(fma(abs(hue - 0.5), 6.0, -1.0),
                            fma(abs(hue - 1.0 / 3.0), -6.0, 2.0),
                            fma(abs(hue - 2.0 / 3.0), -6.0, 2.0));
    return vec4<f32>(fma(vec3<f32>(upper - lower), clamp(weights, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(lower)), input_pixel.a);
}

fn warp_levels(index: u32) -> vec4<u32> {
    let scaled = first(index) * 65535.0;
    let whole = vec4<u32>(scaled);
    return whole + vec4<u32>(scaled - vec4<f32>(whole) >= vec4<f32>(0.5));
}

fn nearest_warp_coordinate(uv: f32, extent: u32, tile: bool) -> u32 {
    let fraction = uv - trunc(uv);
    let wrapped = min(select(fraction, fraction + 1.0, fraction < 0.0), bitcast<f32>(0x3f7fffffu));
    let bounded = select(clamp(uv, -1.0, 2.0), wrapped, tile);
    return u32(clamp(i32(floor(bounded * f32(extent))), 0, i32(extent) - 1));
}

fn material_warp_pixel(pos: vec2<u32>, i: u32) -> vec4<f32> {
    let size = settings.size.xy;
    let repeat = vec2<bool>((settings.operation.y & 1u) != 0u, (settings.operation.y & 2u) != 0u);
    let uv = (vec2<f32>(pos) + 0.5) / vec2<f32>(size);
    let center = bitcast<f32>(b[i]);
    var amount = vec2<f32>(center);
    if settings.operation.z == 0u {
        let left = address(i32(pos.x) - 1, size.x, repeat.x);
        let above = address(i32(pos.y) - 1, size.y, repeat.y);
        amount = vec2<f32>(center - bitcast<f32>(b[pos.y * size.x + left]), center - bitcast<f32>(b[above * size.x + pos.x]));
    }
    let warped = fma(bitcast<vec2<f32>>(settings.parameters.xy), amount, uv);
    if settings.operation.w != 0u {
        let x = nearest_warp_coordinate(warped.x, size.x, repeat.x);
        let y = nearest_warp_coordinate(warped.y, size.y, repeat.y);
        return first(y * size.x + x);
    }

    let x = axis(warped.x, size.x, repeat.x);
    let y = axis(warped.y, size.y, repeat.y);
    let diagonal = (x.z * y.z + 128u) / 256u;
    let bottom = y.z - diagonal;
    let sum = warp_levels(y.x * size.x + x.x) * (256u - x.z - bottom) + warp_levels(y.x * size.x + x.y) * (x.z - diagonal)
        + warp_levels(y.y * size.x + x.x) * bottom + warp_levels(y.y * size.x + x.y) * diagonal;
    let code = (sum + 128u) / 256u;
    return vec4<f32>(unorm16[code.x], unorm16[code.y], unorm16[code.z], unorm16[code.w]);
}
