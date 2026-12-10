@group(0) @binding(0) var<storage, read> parameters: array<vec4f>;
@group(0) @binding(1) var<storage, read_write> output_plane: array<u32>;
@group(0) @binding(2) var<storage, read> unorm16: array<f32>;

@compute @workgroup_size(8, 8)
fn cook_function(@builtin(global_invocation_id) id: vec3u) {
    let settings = parameters[0];
    let size = vec2u(settings.xy);
    if any(id.xy >= size) {
        return;
    }

    let maximum = u32(settings.z);
    if maximum == 0u {
        let value = bitcast<vec4u>(evaluate_function(vec2f(0.0)));
        output_plane[0] = value.x;
        output_plane[1] = value.y;
        output_plane[2] = value.z;
        output_plane[3] = value.w;
        return;
    }

    // Power-of-two dimensions give the same half-texel coordinates as the CPU.
    let position = ldexp(vec2f(id.xy) + vec2f(0.5), -vec2i(firstTrailingBit(size)));
    let pixel = evaluate_function(position);
    let index = id.y * size.x + id.x;
    if settings.w == 1.0 {
        output_plane[index] = bitcast<u32>(store_channel(pixel.x, maximum));
    } else {
        let r = store_code(pixel.r, maximum);
        let g = store_code(pixel.g, maximum);
        let b = store_code(pixel.b, maximum);
        let a = store_code(pixel.a, maximum);
        output_plane[index * 2u] = r | (g << 16u);
        output_plane[index * 2u + 1u] = b | (a << 16u);
    }
}
