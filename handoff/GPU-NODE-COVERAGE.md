# MaterialCraft GPU node coverage

The target is native graph evaluation on one GPU device. Pixel and value results should stay on that device through downstream nodes, graph instances and interactive previews. Resource decoding and file encoding are I/O boundaries. Bindings, format, tiling and execution on a smaller adapter are part of coverage.

The inventory follows all 29 entries in the atomic node catalog. Nested library materials reuse this catalog. The function graph has a separate catalog of 85 operators, with partial coverage through the compiled Pixel Processor and Value Processor paths.

| Node | Current local GPU path | Remaining GPU work |
| --- | --- | --- |
| Bitmap | GPU consumers can upload the decoded image | Retain the uploaded source and move its graph resizing and color conversion to the GPU |
| Blend | Resident normalized blends and compatible grayscale Switch chains | Remaining blend modes, mismatched input sizes, floating-point formats and retaining selected GPU inputs |
| Blur | GPU normalized axial blur, including resident same-size grayscale | Resident color and host inputs, short windows, floating-point formats, resize and oversized buffers |
| Channels Shuffle | Resident normalized channel routing, including grayscale alpha | Resized inputs and floating-point formats |
| Curve | CPU | Resident normalized and floating-point tone mapping |
| Directional Blur | Resident tiled oblique normalized grayscale, GPU wide axial blur | Resident axial output, short windows, untiled axes, RGBA and floating-point formats |
| Directional Warp | Resident normalized grayscale and color on matching grids | Floating-point formats and resident paths for differing image or intensity-map sizes |
| Distance | CPU | GPU distance transform with the same tie, mask and tiling rules |
| Emboss | CPU | Resident height sampling and lighting |
| FX Map | Resident output and compatible resident gray background | Stamps from bitmap inputs, color, high precision, and GPU construction of the stamp list for compatible graphs |
| Gradient (Dynamic) | CPU | Resident ramp preparation and sampling |
| Gradient Map | Resident normalized grayscale input | Resize and floating-point variants |
| Grayscale Conversion | Resident normalized weighted RGBA conversion | Resized inputs and floating-point formats |
| HSL | Resident normalized adjustment with the same reciprocal and alpha handling as the CPU | Resized inputs and floating-point formats |
| Levels | Resident normalized grayscale and color with a compatible device or canonical host input | Noncanonical inputs, resizing and floating-point levels |
| Normal | Resident normalized grayscale input | Floating-point and resizing |
| Pixel Processor | Resident normalized grayscale for eligible image-free programs, resident device-value programs | Image sampling, remaining operations, colors and storage formats across both compiler paths |
| SVG | CPU | GPU rasterization of decoded vector shapes |
| Sharpen | Resident normalized Laplacian with independent tiling axes | Resizing and floating-point formats |
| Text | CPU | GPU glyph rasterization/compositing after shaping |
| Transformation 2D | CPU | Resident geometric sampling and wrapping |
| Uniform | Resident normalized grayscale and color | Floating-point storage |
| Value Processor | Partial device-expression compiler and resident value wires | Image sampling and unported control, type and arithmetic operations, including downstream node parameters |
| Warp | Resident normalized grayscale and color on matching grids, bilinear and nearest | Floating-point formats and resident paths for differing image or gradient-map sizes |
| Input Color | Resident graph bridge when shape, kind and storage precision match | GPU conversion where these differ |
| Input Grayscale | Resident graph bridge when shape, kind and storage precision match | GPU conversion where these differ |
| Input Value | Host parameter bridge | Device value wires across graph inputs where they feed compute |
| Output | Resident pass-through for compatible graph consumers | GPU format/size conversion and removal of preview-driven host views |
| Dot | Resident pass-through for compatible image size | Resident converted outputs and device values without a CPU consumer |

Since b04462bc (11 December 2026) the 2D view draws resident outputs on the window's device without a host readback; only the histogram, Copy, Save and screenshots read the image back on request. The 3D view converts resident map buffers to textures for its sampler and caches each conversion by source plane. Blur reads its base level in place on adapters with at least five storage slots (deviceCopyBytes 0); four-slot adapters keep the copy into the reduction pyramid.

Weathered Copper Panels exercises six exported maps and nested FX Maps. Hardware tests verify resident FX Map backgrounds, a GPU histogram, the normalized point filters and normalized warps. The evaluator test checks handle identity and cache invalidation across a graph instance. Coverage also needs targeted fixtures for CPU-only nodes and varying channel types, storage formats, dimensions, and tiling.
