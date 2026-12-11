use super::*;
use craft_texture::Kind;
use materialcraft_nodes::{CookContext, find, output_precision, resolve_params};
use std::collections::BTreeMap;

#[test]
#[ignore = "requires an admitted compute adapter"]
fn a_busy_filter_executor_waits_and_returns_a_device_plane() {
    use std::{sync::mpsc, thread, time::Duration};

    let executor = NativeFilters::new(true, None);
    let occupied = executor.device.lock().unwrap();
    let (started_tx, started_rx) = mpsc::channel();
    let (done_tx, done_rx) = mpsc::channel();

    thread::scope(|scope| {
        let executor = &executor;
        let worker = scope.spawn(move || {
            started_tx.send(()).unwrap();
            let pass = MaterialPass::Uniform { color: [0.25, 0.5, 0.75, 1.0] };
            let output = executor.material_pass(&pass, &[], [64; 2], Kind::Color, OutputFormat::U16, None);
            done_tx.send(()).unwrap();
            output
        });

        started_rx.recv().unwrap();
        let finished_while_occupied = done_rx.recv_timeout(Duration::from_millis(100)).is_ok();
        drop(occupied);

        let result = worker.join().unwrap();
        assert!(!finished_while_occupied, "a busy executor must wait rather than decline the filter");
        let (plane, execution) = result.expect("the waiting filter must produce a GPU result");
        assert_eq!(execution.dispatches, 1);
        assert!(plane.download().is_some());
    });
}

#[test]
#[ignore = "requires an admitted compute adapter"]
fn resident_switch_preserves_fractional_weights_at_u16_rounding_boundaries() {
    let executor = NativeFilters::new(true, None);
    let plane = |stride: u16| Image::gray(256, 256, |x, y| f32::from(((y * 256 + x) as u16).wrapping_mul(stride)) / 65535.0).with_integer_sampling(true);
    let fg = plane(1571);
    let bg = plane(9041);
    for opacity in [0.1_f32, 0.2713, 0.8] {
        let filters = [
            GrayFilter::Switch { foreground: 0, background: 1, opacity, destination: OutputFormat::U16 },
            GrayFilter::Switch { foreground: 2, background: 2, opacity: 1.0, destination: OutputFormat::U16 },
        ];
        let reference = Image::gray(256, 256, |x, y| {
            let foreground = fg.get_gray(i64::from(x), i64::from(y), false) * opacity;
            bg.get_gray(i64::from(x), i64::from(y), false).mul_add(1.0 - opacity, foreground)
        });
        let expected = output_precision::apply(reference, OutputFormat::U16);
        let (actual, stats) = executor.gray_filters(&[&fg, &bg], &filters, None).unwrap();
        assert_eq!(stats.dispatches, 2);
        let mismatch = actual.data().iter().zip(expected.data()).position(|(a, b)| a.to_bits() != b.to_bits());
        assert_eq!(mismatch, None, "stored Switch with opacity {opacity}");
    }
}

#[test]
#[ignore = "requires an admitted compute adapter"]
fn resident_warps_and_switches_match_each_stored_cpu_channel_with_one_readback() {
    use materialcraft_core::Value;
    let executor = NativeFilters::new(true, None);
    let source = Image::gray(64, 32, |x, y| ((x * 1297 + y * 121) % 65536) as f32 / 65535.0).with_integer_sampling(true);
    let map = Image::gray(64, 32, |x, y| ((x ^ y) % 17) as f32 / 16.0).with_integer_sampling(true);
    let mut cpu = vec![source.clone(), map.clone()];
    let mut filters = Vec::new();
    let mut formats = vec![OutputFormat::U16; 2];
    let variables = BTreeMap::from([("$tiling".into(), Value::Int(1))]);
    for (name, a, b, weight, destination) in [
        ("directional_warp", 0, 1, 0.5, OutputFormat::U16),
        ("blend", 2, 0, 0.35, OutputFormat::U8),
        ("directional_warp", 3, 1, 0.875, OutputFormat::U16),
        ("blend", 2, 4, 0.2713, OutputFormat::U16),
    ] {
        let definition = find(name).unwrap();
        let params = if name == "directional_warp" {
            let sampling = WarpSampling::new(64, 32, 13.5, weight, [true, false], destination);
            filters.push(GrayFilter::DirectionalWarp { source: a, map: b, sampling });
            BTreeMap::from([("angle".into(), Value::Float(weight)), ("intensity".into(), Value::Float(13.5))])
        } else {
            filters.push(GrayFilter::Switch { foreground: a, background: b, opacity: weight, destination });
            BTreeMap::from([("mode".into(), Value::Enum(7)), ("opacity".into(), Value::Float(weight))])
        };
        let params = resolve_params(definition, &params);
        let images = [Some(cpu[a].clone()), Some(cpu[b].clone())];
        let context = CookContext {
            w: 64,
            h: 32,
            seed: 0,
            tile: false,
            inputs: &images,
            input_formats: &[formats[a], formats[b]],
            format: destination,
            params: &params,
            vars: &variables,
            resource: &|_| None,
        };
        cpu.push(output_precision::apply((definition.cook)(&context).unwrap().remove(0), destination));
        formats.push(destination);
    }
    let inputs = [&source, &map];
    assert!(executor.gray_filters(&inputs, &filters, Some(&AtomicBool::new(true))).is_none());
    let (image, stats) = executor.gray_filters(&inputs, &filters, None).unwrap();
    assert_eq!(image, *cpu.last().unwrap());
    assert!(image.integer_sampling());
    assert_eq!(stats.dispatches as usize, filters.len());
    assert_eq!(stats.readback_bytes, size_of_val(image.data()) as u64);
}

#[test]
fn an_isolated_warp_stays_on_cpu_and_the_next_demand_finishes_device_selection() {
    let mut state = FilterDeviceState::default();
    assert!(state.acquire(false, true, None).is_none());
    assert!(matches!(state, FilterDeviceState::WarpSeen));

    let available = state.acquire(false, true, None).is_some();
    assert!(matches!(state, FilterDeviceState::Ready(_) | FilterDeviceState::Unavailable));
    let reused = state.acquire(false, false, None);
    assert_eq!(reused.is_some(), available);
    if let Some((_, setup_ms)) = reused {
        assert_eq!(setup_ms, 0.0);
    }
}

#[test]
#[ignore = "requires an admitted compute adapter"]
fn directional_warp_matches_the_cpu_at_texel_ties_and_across_tiled_edges() {
    use materialcraft_core::Value;
    use materialcraft_nodes::atomic::directional_warp_with;

    let executor = NativeFilters::new(true, None);
    let def = find("directional_warp").unwrap();
    let source = Image::gray(128, 64, |x, y| ((x + 353 * y).wrapping_mul(2654435761) >> 16) as f32 / 65535.0).with_integer_sampling(true);
    for (width, height) in [(64, 32), (128, 64)] {
        let map = Image::gray(width, height, |x, y| match (x + y) % 4 {
            0 => 0.0,
            1 => 1.0,
            2 => 0.5,
            _ => ((41 * x + 179 * y).wrapping_mul(2654435761) >> 16) as f32 / 65535.0,
        })
        .with_integer_sampling(true);
        let images = [Some(source.clone()), Some(map)];
        for format in [OutputFormat::U8, OutputFormat::U16] {
            for (angle, strength, tiling) in [(0.0, 1.0 / 64.0, 0), (0.25, 32.0, 1), (0.03125, -23.75, 2), (0.7125, 375.25, 3), (0.5, 1.0 / 32.0, 3)] {
                let vars = BTreeMap::from([("$tiling".into(), Value::Int(tiling))]);
                let params = resolve_params(def, &BTreeMap::from([("intensity".into(), Value::Float(strength)), ("angle".into(), Value::Float(angle))]));
                let ctx = CookContext {
                    w: width,
                    h: height,
                    seed: 0,
                    tile: false,
                    inputs: &images,
                    input_formats: &[OutputFormat::U16; 2],
                    params: &params,
                    vars: &vars,
                    resource: &|_| None,
                    format,
                };
                let expected = output_precision::apply((def.cook)(&ctx).unwrap().remove(0), format);
                let actual = directional_warp_with(&ctx, &mut |image, amount, sampling| {
                    let (output, stats) = executor.directional_warp(image, amount, sampling, None).expect("device warp required");
                    assert_eq!(stats.dispatches, 1);
                    Ok(Some(output))
                })
                .unwrap()
                .remove(0);
                assert!(actual.integer_sampling());
                let difference = actual.data().iter().zip(expected.data()).enumerate().find(|(_, (a, b))| a.to_bits() != b.to_bits());
                assert!(difference.is_none(), "{width}x{height} {angle} {strength} {tiling} {format:?}: {difference:?}");
            }
        }
    }
    let sampling = WarpSampling { step: [0.1, -0.2], tiling: [false, true], destination: OutputFormat::U16 };
    let large_source = Image::gray(4096, 4096, |_, _| 0.5).with_integer_sampling(true);
    let small_map = Image::gray(8, 8, |_, _| 0.0).with_integer_sampling(true);
    let (first, _) = executor.directional_warp(&large_source, &small_map, sampling, None).unwrap();
    let (again, repeated) = executor.directional_warp(&large_source, &small_map, sampling, None).unwrap();
    assert_eq!(first.data(), again.data());
    assert_eq!(repeated.input_upload_bytes, 0, "the next warp can reuse the same 4K input pair");
    assert_eq!(repeated.reused_input_bytes, (size_of_val(large_source.data()) + size_of_val(small_map.data())) as u64);
    let source = Image::gray(32, 32, |x, y| ((x + 13 * y) % 67) as f32 / 67.0).with_integer_sampling(true);
    let (output, uploaded) = executor.directional_warp(&source, &source, sampling, None).unwrap();
    assert_eq!(uploaded.input_upload_bytes, size_of_val(source.data()) as u64, "one shared input uploads once");
    let (_, reused) = executor.directional_warp(&output, &output, sampling, None).unwrap();
    assert_eq!(reused.input_upload_bytes, 0);
    let (_, fanout) = executor.directional_warp(&source, &output, WarpSampling { step: [-0.3, 0.7], ..sampling }, None).unwrap();
    assert_eq!(fanout.input_upload_bytes, size_of_val(source.data()) as u64);
    assert_eq!(fanout.reused_input_bytes, size_of_val(output.data()) as u64);
    let (_, sibling) = executor.directional_warp(&source, &output, sampling, None).unwrap();
    assert_eq!(sibling.input_upload_bytes, 0);
    assert_eq!(sibling.reused_input_bytes, fanout.input_upload_bytes + fanout.reused_input_bytes);
    assert!(executor.directional_warp(&source, &source, WarpSampling { destination: OutputFormat::F16, ..sampling }, None).is_none());
    let hdr = Image::gray(32, 32, |_, _| 1.25);
    assert!(executor.directional_warp(&source, &hdr, sampling, None).is_none());
    let tiny = Image::gray(32, 32, |_, _| f32::from_bits(1));
    assert!(executor.directional_warp(&source, &tiny, sampling, None).is_none());
    assert!(executor.directional_warp(&source, &source, sampling, Some(&AtomicBool::new(true))).is_none());
}

// Generated channel patterns are original to this test. The ignored replay requires a
// real GPU compute submission and fails on a missing adapter
#[test]
#[ignore = "requires compute dispatch on a physical or software adapter"]
fn normalized_filters_match_every_stored_channel_and_recover_after_device_loss() {
    let executor = NativeFilters::new(true, None);
    let mut input = Image::generate(64, 32, Kind::Color, |x, y| {
        std::array::from_fn(|c| (((x * 131 + y * 719 + (c as u32 * 37)).wrapping_mul(2_654_435_761)) >> 16) as f32 / 65535.0)
    })
    .with_integer_sampling(true);
    let vars = BTreeMap::from([("$tiling".into(), materialcraft_core::Value::Int(1))]);
    let cancel = AtomicBool::new(false);

    for (name, format, intensity, angle) in
        [("blur", OutputFormat::U16, 31.75, 0.0), ("directional_blur", OutputFormat::U8, 24.25, 0.25), ("blur", OutputFormat::U8, 27.25, 0.0)]
    {
        let def = find(name).unwrap();
        let params = resolve_params(
            def,
            &BTreeMap::from([("intensity".into(), materialcraft_core::Value::Float(intensity)), ("angle".into(), materialcraft_core::Value::Float(angle))]),
        );
        let images = [Some(input.clone())];
        let ctx = CookContext {
            w: input.width(),
            h: input.height(),
            seed: 72,
            tile: true,
            inputs: &images,
            input_formats: &[OutputFormat::U16],
            params: &params,
            vars: &vars,
            resource: &|_| None,
            format,
        };
        let expected = output_precision::apply((def.cook)(&ctx).unwrap().remove(0), format);
        let mut dispatches = 0;
        let mut dispatch = |image: &Image, axes: &[BlurAxis], format| {
            let (result, adapter) = executor.execute(image, axes, format, Some(&cancel)).expect("GPU dispatch and readback required");
            println!("{name} {format:?} on {}", adapter.adapter);
            dispatches += 1;
            Ok(Some(result))
        };
        let result = if name == "blur" {
            materialcraft_nodes::atomic::blur_with(&ctx, &mut dispatch)
        } else {
            materialcraft_nodes::atomic::directional_blur_with(&ctx, &mut dispatch)
        }
        .unwrap()
        .remove(0);

        assert_eq!(dispatches, 1);
        assert!(result.integer_sampling());
        assert_eq!(result.data(), expected.data());
        input = if format == OutputFormat::U8 { result.to_gray().with_integer_sampling(true) } else { result };
    }

    let passes = [BlurAxis { reach: 7.75, horizontal: true, tile: true }];
    assert!(executor.execute(&input, &passes, OutputFormat::F16, None).is_none());
    let (resident, _) = executor.execute(&input, &passes, OutputFormat::U16, None).unwrap();
    let hdr = Image::filled(input.width(), input.height(), input.kind(), [2.0; 4]).with_integer_sampling(true);
    assert!(executor.execute(&hdr, &passes, OutputFormat::U16, None).is_none());
    let (_, reused) = executor.execute(&resident, &passes, OutputFormat::U16, None).unwrap();
    assert_eq!(reused.input_upload_bytes, 0, "a declined job must leave the previous device output available");
    cancel.store(true, Ordering::Relaxed);
    assert!(executor.execute(&input, &passes, OutputFormat::U16, Some(&cancel)).is_none());

    {
        let mut slot = executor.device.lock().unwrap();
        let (device, _) = slot.acquire(true, false, None).unwrap();
        let cancelled_job = device.submit(&input, &passes, 65535, || false).unwrap();
        assert!(cancelled_job.finish(&device.opened, input.width(), input.height(), input.kind(), || true).is_none());

        let submission = device.submit(&input, &passes, 65535, || false).unwrap();
        device.opened.device.destroy();
        device.opened.health.probe(&device.opened.device);
        assert!(submission.finish(&device.opened, input.width(), input.height(), input.kind(), || false).is_none());
    }

    // The first cook observing loss declines, and the next opens a fresh device
    assert!(executor.execute(&input, &passes, OutputFormat::U16, None).is_none());
    let (recovered, _) = executor.execute(&input, &passes, OutputFormat::U16, None).unwrap();
    assert_eq!(recovered.data(), resident.data());

    {
        let mut slot = executor.device.lock().unwrap();
        let (device, _) = slot.acquire(true, false, None).unwrap();
        device.opened.health.mark(craft_gpu_device::Fault::Error(craft_gpu_device::OUT_OF_MEMORY.into()));
    }
    assert!(executor.execute(&input, &passes, OutputFormat::U16, None).is_none());
    let (retried, _) = executor.execute(&input, &passes, OutputFormat::U16, None).unwrap();
    assert_eq!(retried.data(), resident.data());
}

/// Pause at each ownership boundary when an external WDDM recorder is attached.
#[test]
#[ignore = "physical compute cancellation and memory replay"]
fn repeated_post_submission_cancellation_recovers_the_same_pixels() {
    use std::io::{self, Write};
    use std::time::Instant;
    let recording = std::env::var_os("MC_FILTER_MEMORY_CHECKPOINTS").is_some();
    let checkpoint = |stage: &str| {
        if recording {
            println!("gpu-checkpoint {stage}");
            io::stdout().flush().unwrap();
            assert!(io::stdin().read_line(&mut String::new()).unwrap() > 0, "memory recorder disconnected at {stage}");
        }
    };
    let executor = NativeFilters::new(true, None);
    let input = Image::gray(1024, 1024, |x, y| f32::from(((x * 73) ^ (y * 251)) as u16) / 65535.0).with_integer_sampling(true);
    let passes = [BlurAxis { reach: 7.75, horizontal: true, tile: true }];
    checkpoint("before-open");
    let (reference, initial) = executor.execute(&input, &passes, OutputFormat::U16, None).expect("GPU completion required");
    println!("gpu-cancel-adapter {}", initial.adapter);
    checkpoint("warm");
    {
        let mut slot = executor.device.lock().unwrap();
        let (device, _) = slot.acquire(true, false, None).unwrap();
        for attempt in 1..=8 {
            let start = Instant::now();
            let job = device.submit(&input, &passes, 65535, || false).unwrap();
            assert!(job.dispatches > 0);
            if attempt == 1 {
                checkpoint("submitted");
            }
            assert!(device.finish(job, start, [input.width(), input.height()], input.kind(), || true).is_none());
            if attempt == 1 {
                checkpoint("drained-one");
            }
        }
    }
    checkpoint("drained-eight");
    let (retry, completed) = executor.execute(&input, &passes, OutputFormat::U16, None).unwrap();
    assert_eq!(completed.adapter, initial.adapter);
    assert!(completed.dispatches > 0 && retry.data() == reference.data());
    checkpoint("recovered");
    drop(executor);
    checkpoint("closed");
}

#[test]
#[ignore = "requires a compute adapter for a resource-limited device"]
fn oversized_dispatch_declines_before_allocation_and_the_device_accepts_the_next_job() {
    use craft_gpu_device::{Preference, Request, open};

    let axis = [BlurAxis { reach: 7.25, horizontal: false, tile: false }];
    let image = |width, height| Image::gray(width, height, |x, y| ((x ^ y) % width) as f32 / width as f32).with_integer_sampling(true);
    // A 256² gray plane fills the 256 KiB binding exactly
    // A fifth storage slot admits it and declines one more row, and four slots must also fit the reduced levels
    for (slots, admitted, declined) in [(wgpu::Limits::default().max_storage_buffers_per_shader_stage, [256, 256], [256, 257]), (4, [32, 32], [256, 256])] {
        let limits = wgpu::Limits { max_storage_buffer_binding_size: 1 << 18, max_storage_buffers_per_shader_stage: slots, ..Default::default() };
        let request = Request { limits: Some(limits), ..Default::default() };
        let opened = open(&super::blur_device::filter_instance().unwrap(), None, &Preference::Auto, &request).unwrap();
        let mut device = BlurDevice::from_opened(opened, true).unwrap();
        assert!(device.filter(&image(declined[0], declined[1]), &axis, 65535, || false).is_none(), "{slots} storage slots");
        assert!(device.filter(&image(admitted[0], admitted[1]), &axis, 65535, || false).is_some(), "{slots} storage slots");
        let sampling = WarpSampling { step: [-0.7, 0.3], tiling: [true, false], destination: OutputFormat::U16 };
        let map = image(32, 32);
        let warp = [GrayFilter::DirectionalWarp { source: 0, map: 1, sampling }];
        assert!(device.filters(&[&image(512, 512), &map], &warp, &map, &|| false).is_none(), "{slots} storage slots");
        assert!(device.filters(&[&map, &map], &warp, &map, &|| false).is_some(), "{slots} storage slots");
    }
}

#[test]
#[ignore = "requires an admitted compute adapter"]
fn mixed_and_individual_grayscale_fx_map_shapes_match_cpu() {
    use materialcraft_core::{PatternGraph, PatternNodeKind, Value};
    use materialcraft_nodes::atomic::{ComputedImage, MaterialImage};

    let executor = NativeFilters::new(true, None);
    let def = find("fx_map").unwrap();
    let mut failures = Vec::new();

    for pattern in 2..=20 {
        let mixed = pattern == 19;
        let hard_center = pattern == 20;
        let cases = if hard_center { &[(0.0, 1.0, 0), (0.1375, 1.0, 0)][..] } else { &[(0.0, 0.41, 0), (0.1375, 0.71, 2), (0.25, 1.0, 0)] };
        let mut draws = false;
        for &(rotation, variation, blend) in cases {
            let (width, height, size, offset, tile) =
                if hard_center { (32, 32, [0.125; 2], [-0.453125, 0.0], false) } else { (128, 64, [0.73, 0.81], [0.33, -0.07], true) };
            let mut graph = PatternGraph::with_root(PatternNodeKind::Quadrant);
            if mixed {
                for (slot, pattern) in [2, 6, 9, 18].into_iter().enumerate() {
                    let child = graph.add(PatternNodeKind::Quadrant).unwrap();
                    graph.nodes[0].children[slot] = Some(child);
                    graph.nodes[slot + 1].parameters = BTreeMap::from([
                        ("patterntype".into(), Value::Int(pattern)),
                        ("patternrotation".into(), Value::Float(rotation)),
                        ("patternsize".into(), Value::Float2([1.37, 1.48])),
                        ("patternsuppl".into(), Value::Float(variation)),
                        ("blendingmode".into(), Value::Int(2)),
                        ("opacity".into(), Value::Float4([0.63, 0.63, 0.63, 1.0])),
                    ]);
                }
            }
            graph.nodes[0].parameters = BTreeMap::from([
                (
                    "patterntype".into(),
                    Value::Int(if mixed {
                        17
                    } else if hard_center {
                        12
                    } else {
                        pattern
                    }),
                ),
                ("patternsize".into(), Value::Float2(size)),
                ("frameoffset".into(), Value::Float2(offset)),
                ("patternrotation".into(), Value::Float(rotation)),
                ("patternsuppl".into(), Value::Float(variation)),
                ("blendingmode".into(), Value::Int(blend)),
                ("opacity".into(), Value::Float4([0.43, 0.43, 0.43, 1.0])),
            ]);
            let params = resolve_params(
                def,
                &BTreeMap::from([
                    ("pattern".into(), Value::PatternGraph(Box::new(graph))),
                    ("background".into(), Value::Float4([0.07; 4])),
                    ("color_mode".into(), Value::Bool(false)),
                ]),
            );
            let vars = BTreeMap::from([("$tiling".into(), Value::Int(if tile { 3 } else { 0 }))]);
            let ctx = CookContext {
                w: width,
                h: height,
                seed: 1,
                format: OutputFormat::U16,
                tile,
                inputs: &[],
                input_formats: &[],
                params: &params,
                vars: &vars,
                resource: &|_| None,
            };
            let reference = output_precision::apply((def.cook)(&ctx).unwrap().remove(0), ctx.format);
            let (actual, _, stats) = materialcraft_nodes::pattern::cook_with_executor(&ctx, &[], false, ctx.format, None, Some(&executor), None).unwrap();
            draws |= reference.data().iter().any(|&pixel| pixel != reference.data()[0]);
            let stats = stats.expect("an eligible procedural pattern must dispatch on the GPU");
            assert_eq!((stats.dispatches, stats.readback_bytes), (1, 0), "GPU path for {pattern}/{rotation}/{variation}");
            let ComputedImage::Device(plane) = actual else { panic!("pattern output must remain on the device") };
            let expected_bins = if pattern == 2 && rotation == 0.0 {
                let background = MaterialImage::new([width, height], Kind::Gray, ctx.format, Arc::clone(&plane), || None);
                let without_host_background = CookContext { inputs: &[None], input_formats: &[ctx.format], ..ctx };
                let (second, _, stats) = materialcraft_nodes::pattern::cook_with_executor(
                    &without_host_background,
                    &[],
                    false,
                    ctx.format,
                    Some(&background),
                    Some(&executor),
                    None,
                )
                .unwrap();
                assert!(matches!(second, ComputedImage::Device(_)));
                assert!(background.ready_host().is_none());
                let stats = stats.unwrap();
                assert_eq!(stats.reused_input_bytes, u64::from(width) * u64::from(height) * 4);
                assert_eq!(stats.readback_bytes, 0);
                Some(plane.histogram().expect("Levels can read bin counts from the device"))
            } else {
                None
            };
            let actual = plane.download().unwrap();
            if let Some(histogram) = expected_bins {
                let mut bins = [0; 256];
                for &sample in actual.data() {
                    bins[(sample * 255.0).round() as usize] += 1;
                }
                assert_eq!(histogram, [bins]);
            }
            let code = |sample: f32| (sample * 65535.0).round() as u32;
            let (pixel, maximum) = actual
                .data()
                .iter()
                .zip(reference.data())
                .enumerate()
                .map(|(i, (&a, &b))| {
                    assert!(a.is_finite() && b.is_finite());
                    (i, code(a).abs_diff(code(b)))
                })
                .max_by_key(|&(_, diff)| diff)
                .unwrap();
            if maximum > 2 {
                failures.push((pattern, rotation, variation, pixel, maximum));
            }
        }
        assert!(draws, "the test never drew a visible stamp for {pattern}");
    }

    assert!(failures.is_empty(), "CPU/GPU differences (pattern, rotation, variation, pixel, U16 codes): {failures:?}");
}

#[test]
#[ignore = "requires an admitted compute adapter"]
fn gray_filter_plan_reuses_packed_inputs_without_expanding_host_storage() {
    let executor = NativeFilters::new(true, None);
    let packed = |stride: u16| {
        let codes = (0_u16..4096).map(|i| i.wrapping_mul(stride)).collect();
        Image::from_unorm16(64, 64, Kind::Gray, codes, &craft_texture::Limits::default()).unwrap()
    };
    let foreground = packed(17);
    let background = packed(113);
    let input_bytes = foreground.storage_bytes() + background.storage_bytes();
    let filters = [
        GrayFilter::Switch { foreground: 0, background: 1, opacity: 0.25, destination: OutputFormat::U16 },
        GrayFilter::Switch { foreground: 2, background: 1, opacity: 0.75, destination: OutputFormat::U16 },
    ];
    let store = |image| output_precision::apply(image, OutputFormat::U16);
    let first = store(Image::gray(64, 64, |x, y| {
        let a = foreground.get_gray(i64::from(x), i64::from(y), false);
        let b = background.get_gray(i64::from(x), i64::from(y), false);
        b.mul_add(0.75, a * 0.25)
    }));
    let expected = store(Image::gray(64, 64, |x, y| {
        let a = first.get_gray(i64::from(x), i64::from(y), false);
        let b = background.get_gray(i64::from(x), i64::from(y), false);
        b.mul_add(0.25, a * 0.75)
    }));

    let inputs = [&foreground, &background];
    let (actual, cold) = executor.gray_filters(&inputs, &filters, None).unwrap();
    let (again, warm) = executor.gray_filters(&inputs, &filters, None).unwrap();

    assert_eq!(cold.dispatches, 2);
    assert_eq!(cold.input_upload_bytes, 2 * 64 * 64 * 4);
    assert_eq!(cold.readback_bytes, 64 * 64 * 4);
    assert_eq!(warm.input_upload_bytes, 0);
    assert_eq!(warm.reused_input_bytes, cold.input_upload_bytes);
    assert_eq!(foreground.storage_bytes() + background.storage_bytes(), input_bytes);
    assert_eq!(actual, expected);
    assert_eq!(again, expected);
}

#[test]
#[ignore = "requires an admitted compute adapter"]
fn oblique_directional_blur_keeps_its_normalized_result_on_device() {
    use craft_gpu_device::{Preference, Request, open};
    use materialcraft_core::Value;

    let limits = wgpu::Limits { max_storage_buffer_binding_size: 1 << 18, max_storage_buffers_per_shader_stage: 4, ..Default::default() };
    let request = Request { limits: Some(limits), ..Default::default() };
    let opened = open(&super::blur_device::filter_instance().unwrap(), None, &Preference::Auto, &request).unwrap();
    let executor = NativeFilters::new(true, None);
    *executor.device.lock().unwrap() = FilterDeviceState::Ready(Box::new(BlurDevice::from_opened(opened, true).unwrap()));
    let definition = find("directional_blur").unwrap();
    let source = Image::gray(128, 64, |x, y| (((x ^ y) * 719 + y * 151) % 65536) as f32 / 65535.0).with_integer_sampling(true);
    let variables = BTreeMap::new();
    let inputs = [Some(source.clone())];
    let material = [Some(MaterialInput::Host(&source))];

    for (angle, format) in [(0.081, OutputFormat::U16), (0.214, OutputFormat::U16), (-0.329, OutputFormat::U8), (0.125, OutputFormat::U16)] {
        let parameters = resolve_params(definition, &BTreeMap::from([("angle".into(), Value::Float(angle)), ("intensity".into(), Value::Float(42.0))]));
        let context = CookContext {
            w: 128,
            h: 64,
            format,
            seed: 0,
            tile: true,
            inputs: &inputs,
            input_formats: &[OutputFormat::U16],
            params: &parameters,
            resource: &|_| None,
            vars: &variables,
        };
        let expected = output_precision::apply((definition.cook)(&context).unwrap().remove(0), format);
        let (pass, kind) = MaterialPass::prepare(definition.id, &context, &material).expect("an oblique normalized blur must have a GPU pass");
        let (plane, stats) = executor.material_pass(&pass, &material, [128, 64], kind, format, None).expect("the GPU must publish a resident result");
        assert_eq!(stats.readback_bytes, 0);
        assert!(stats.dispatches > 2, "the pass must shear, blur and undo the shear");
        let actual = plane.download().unwrap();
        let mismatches = actual.data().iter().zip(expected.data()).filter(|(actual, expected)| actual.to_bits() != expected.to_bits()).count();
        assert_eq!(mismatches, 0, "angle {angle} at {format:?}");
    }
}

#[test]
#[ignore = "requires an admitted compute adapter"]
fn resident_blur_reads_its_shared_input_in_place_and_matches_the_cpu() {
    use craft_gpu_device::{Preference, Request, open};
    use materialcraft_core::Value;
    use materialcraft_nodes::atomic::MaterialImage;

    let definition = find("blur").unwrap();
    let source = Image::gray(128, 64, |x, y| (((x ^ y) * 719 + y * 151) % 65536) as f32 / 65535.0).with_integer_sampling(true);
    let parameters = resolve_params(definition, &BTreeMap::from([("intensity".into(), Value::Float(16.0))]));
    let variables = BTreeMap::new();
    let inputs = [Some(source.clone())];
    let context = CookContext {
        w: 128,
        h: 64,
        format: OutputFormat::U16,
        seed: 0,
        tile: true,
        inputs: &inputs,
        input_formats: &[OutputFormat::U16],
        params: &parameters,
        resource: &|_| None,
        vars: &variables,
    };
    let expected = output_precision::apply((definition.cook)(&context).unwrap().remove(0), OutputFormat::U16);
    let bytes = size_of_val(source.data()) as u64;
    let oblique = find("directional_blur").unwrap();
    let oblique_parameters = resolve_params(oblique, &BTreeMap::from([("angle".into(), Value::Float(0.214)), ("intensity".into(), Value::Float(42.0))]));
    let oblique_context = CookContext { params: &oblique_parameters, ..context };
    let oblique_expected = output_precision::apply((oblique.cook)(&oblique_context).unwrap().remove(0), OutputFormat::U16);

    // A fifth storage slot reads level zero in place, and four slots keep the input and inter-axis copies
    for (slots, copied) in [(wgpu::Limits::default().max_storage_buffers_per_shader_stage, 0), (4, 2 * bytes)] {
        let limits = wgpu::Limits { max_storage_buffers_per_shader_stage: slots, ..Default::default() };
        let request = Request { limits: Some(limits), ..Default::default() };
        let opened = open(&super::blur_device::filter_instance().unwrap(), None, &Preference::Auto, &request).unwrap();
        let device = BlurDevice::from_opened(opened, true).unwrap();
        let shared = device.device_plane(upload_plane(&device.opened.device, "Shared blur input", &source).unwrap(), [128, 64], Kind::Gray);
        let resident = MaterialImage::new([128, 64], Kind::Gray, OutputFormat::U16, shared, || None);
        let executor = NativeFilters::new(true, None);
        *executor.device.lock().unwrap() = FilterDeviceState::Ready(Box::new(device));
        let material = [Some(MaterialInput::Device(&resident))];
        let (pass, kind) = MaterialPass::prepare(definition.id, &context, &material).expect("a resident normalized blur must have a GPU pass");
        let (plane, stats) =
            executor.material_pass(&pass, &material, [128, 64], kind, OutputFormat::U16, None).expect("the GPU must publish a resident result");
        assert_eq!(stats.device_copy_bytes, copied, "{slots} storage slots");
        assert_eq!(plane.download().unwrap().data(), expected.data(), "{slots} storage slots");
        assert_eq!(resident.plane.download().unwrap().data(), source.data(), "the shared input must stay unchanged");

        // The sheared base is a plane of its own and needs no copy on either variant
        let host = [Some(MaterialInput::Host(&source))];
        let (pass, kind) = MaterialPass::prepare(oblique.id, &oblique_context, &host).expect("an oblique normalized blur must have a GPU pass");
        let (plane, stats) = executor.material_pass(&pass, &host, [128, 64], kind, OutputFormat::U16, None).expect("the GPU must publish a resident result");
        assert_eq!(stats.device_copy_bytes, 0, "{slots} storage slots");
        assert_eq!(plane.download().unwrap().data(), oblique_expected.data(), "{slots} storage slots");
    }
}

#[test]
#[ignore = "requires an admitted compute adapter"]
fn pixel_filters_keep_normalized_color_and_grayscale_on_device() {
    use materialcraft_core::Value;

    let mut executor = NativeFilters::new(true, None);
    let [width, height] = [64, 32];
    let code = |n: u32| (n % 65536) as f32 / 65535.0;
    let gray = Image::gray(width, height, |x, y| code(x * 127 + y * 889)).with_integer_sampling(true);
    let color = Image::generate(width, height, Kind::Color, |x, y| {
        let v = x * 271 + y * 1189;
        if x % 4 == 0 { [code(v), code(v + 1), code(v + 2), code(v + 77)] } else { [code(v), code(2 * v), code(4 * v), code(15 * v)] }
    })
    .with_integer_sampling(true);
    let vars = BTreeMap::from([("$tiling".into(), Value::Int(1))]);
    for (name, settings, images) in [
        ("levels", BTreeMap::from([("in_mid".into(), Value::Float4([0.6, 0.3, 0.7, 0.45]))]), [Some(color.clone()), None]),
        ("levels", BTreeMap::from([("out_low".into(), Value::Float(0.13))]), [Some(gray.clone()), None]),
        (
            "grayscale_conversion",
            BTreeMap::from([("flatten_alpha".into(), Value::Bool(true)), ("matte".into(), Value::Float(0.41))]),
            [Some(color.clone()), None],
        ),
        (
            "channels_shuffle",
            BTreeMap::from([("alpha".into(), Value::Enum(3)), ("green".into(), Value::Enum(5)), ("blue".into(), Value::Enum(6))]),
            [Some(gray.clone()), Some(color.clone())],
        ),
        ("sharpen", BTreeMap::from([("intensity".into(), Value::Float(0.6))]), [Some(color.clone()), None]),
        ("sharpen", BTreeMap::new(), [Some(gray.clone()), None]),
        (
            "hsl",
            BTreeMap::from([("hue".into(), Value::Float(0.35)), ("saturation".into(), Value::Float(0.59)), ("lightness".into(), Value::Float(0.63))]),
            [Some(color.clone()), None],
        ),
    ] {
        let definition = find(name).unwrap();
        let params = resolve_params(definition, &settings);
        let context = CookContext {
            w: width,
            h: height,
            seed: 0,
            format: OutputFormat::U16,
            tile: false,
            inputs: &images,
            input_formats: &[OutputFormat::U16; 2],
            params: &params,
            vars: &vars,
            resource: &|_| None,
        };
        let resident = images.each_ref().map(|slot| slot.as_ref().map(MaterialInput::Host));
        let (pass, kind) = MaterialPass::prepare(name, &context, &resident).expect("a normalized same-size image must have a GPU pass");
        let (plane, execution) = executor.material_pass(&pass, &resident, [width, height], kind, context.format, None).unwrap();
        assert_eq!((execution.dispatches, execution.readback_bytes), (1, 0));
        let expected = output_precision::apply((definition.cook)(&context).unwrap().remove(0), context.format);
        let actual = plane.download().unwrap();
        assert_eq!(actual.kind(), expected.kind());
        let delta = actual.data().iter().zip(expected.data()).map(|(&actual, &expected)| (actual - expected).abs()).fold(0.0, f32::max);
        assert!(delta <= 1.01 / 65535.0, "{name} {kind:?} exceeds one U16 level: {delta}");
    }

    let size = [width, height];
    let uniform = MaterialPass::Uniform { color: [0.27; 4] };
    let (plane, _) = executor.material_pass(&uniform, &[], size, Kind::Gray, OutputFormat::U16, None).unwrap();
    let input = materialcraft_nodes::atomic::MaterialImage::new(size, Kind::Gray, OutputFormat::U16, plane, || None);
    executor.force = false;
    let pass = MaterialPass::Sharpen { weights: [1.0, 1.0, 5.0], tile: [true; 2] };
    let (_, execution) = executor
        .material_pass(&pass, &[Some(MaterialInput::Device(&input))], size, Kind::Gray, OutputFormat::U16, None)
        .expect("an already resident preview stays on the GPU at small sizes");
    assert_eq!(execution.input_upload_bytes, 0);
    assert!(input.ready_host().is_none());
}

#[test]
#[ignore = "requires an admitted compute adapter"]
fn preview_histogram_samples_both_tones_in_periodic_images() {
    let executor = NativeFilters::new(true, None);
    let shader = PixelShader {
        source: "fn evaluate_pixel(p: vec2f) -> f32 { let xy = vec2u(p * 512.0); return f32((xy.x + xy.y) & 1u); }".into(),
        uniforms: Vec::new(),
        images: Vec::new(),
        grey: true,
    };
    let (plane, execution) = executor.pixel_processor(&shader, [512; 2], OutputFormat::U16, None).unwrap();
    assert_eq!(execution.readback_bytes, 0);
    let bins = plane.histogram().unwrap();
    assert_eq!(bins[0].iter().sum::<u32>(), 256 * 256);
    assert!(bins[0][0].abs_diff(bins[0][255]) < 2048);
}

#[test]
#[ignore = "requires an admitted compute adapter"]
fn material_warps_keep_the_displacement_and_the_output_resident() {
    use materialcraft_core::Value;
    use materialcraft_nodes::atomic::MaterialImage;

    let mut executor = NativeFilters::new(true, None);
    let size = [64, 32];
    let code = |n: u32| (n % 65536) as f32 / 65535.0;
    let color = Image::generate(size[0], size[1], Kind::Color, |x, y| {
        let v = x * 271 + y * 1189;
        [code(v), code(2 * v), code(4 * v), code(15 * v)]
    })
    .with_integer_sampling(true);
    let shader = PixelShader {
        source: "fn evaluate_pixel(p: vec2f) -> f32 { return fract(p.x * 4.0 + p.y * 3.0); }".into(),
        uniforms: Vec::new(),
        images: Vec::new(),
        grey: true,
    };
    let (map, _) = executor.pixel_processor(&shader, size, OutputFormat::U16, None).unwrap();
    let host = map.download().unwrap();
    let map = MaterialImage::new(size, Kind::Gray, OutputFormat::U16, map, || None);
    let vars = BTreeMap::from([("$tiling".into(), Value::Int(1)), ("$pixelratio".into(), Value::Int(0))]);
    executor.force = false;
    for (name, nearest) in [("directional_warp", false), ("warp", false), ("warp", true)] {
        let definition = find(name).unwrap();
        let parameters = resolve_params(
            definition,
            &BTreeMap::from([("intensity".into(), Value::Float(11.13)), ("angle".into(), Value::Float(-0.2)), ("nearest".into(), Value::Bool(nearest))]),
        );
        let images = [Some(color.clone()), Some(host.clone())];
        let context = CookContext {
            w: size[0],
            h: size[1],
            seed: 0,
            format: OutputFormat::U16,
            tile: false,
            inputs: &images,
            input_formats: &[OutputFormat::U16; 2],
            params: &parameters,
            vars: &vars,
            resource: &|_| None,
        };
        let resident = [Some(MaterialInput::Host(&color)), Some(MaterialInput::Device(&map))];
        let (pass, kind) = MaterialPass::prepare(name, &context, &resident).unwrap();
        let (plane, execution) = executor.material_pass(&pass, &resident, size, kind, context.format, None).unwrap();
        assert_eq!(execution.readback_bytes, 0);
        assert!(execution.reused_input_bytes >= 64 * 32 * 4);
        assert!(map.ready_host().is_none());
        let expected = output_precision::apply((definition.cook)(&context).unwrap().remove(0), context.format);
        let actual = plane.download().unwrap();
        let delta = actual.data().iter().zip(expected.data()).map(|(&actual, &expected)| (actual - expected).abs()).fold(0.0, f32::max);
        assert!(delta <= 1.01 / 65535.0, "{name} nearest={nearest}: {delta}");
    }
}

#[test]
#[ignore = "requires an admitted compute adapter"]
fn material_filters_keep_normalized_intermediates_on_the_device() {
    use materialcraft_core::Value;
    use materialcraft_nodes::atomic::MaterialImage;

    let executor = NativeFilters::new(true, None);
    let source = Image::gray(128, 64, |x, y| ((x * 719 + y * 151) % 65536) as f32 / 65535.0).with_integer_sampling(true);
    let mut cpu = vec![source.clone()];
    let mut results = Vec::new();
    let defaults = BTreeMap::new();

    for (definition, params, pipeline_inputs) in [
        ("blend", BTreeMap::from([("mode".into(), Value::Enum(1)), ("opacity".into(), Value::Float(0.17))]), [Some(0), Some(0), None]),
        ("levels", BTreeMap::from([("in_mid".into(), Value::Float4([0.3; 4]))]), [Some(1), None, None]),
        ("blur", BTreeMap::from([("intensity".into(), Value::Float(16.0))]), [Some(2), None, None]),
        ("gradient_map", BTreeMap::from([("interpolation".into(), Value::Enum(1))]), [Some(3), None, None]),
        ("normal", BTreeMap::from([("height_alpha".into(), Value::Bool(true)), ("intensity".into(), Value::Float(1.7))]), [Some(2), None, None]),
        ("blend", BTreeMap::from([("mode".into(), Value::Enum(2)), ("opacity".into(), Value::Float(0.39))]), [Some(4), Some(5), Some(3)]),
    ] {
        let definition = find(definition).unwrap();
        let parameters = resolve_params(definition, &params);
        let images = pipeline_inputs.map(|slot| slot.map(|i| cpu[i].clone()));
        let context = CookContext {
            w: 128,
            h: 64,
            format: OutputFormat::U16,
            seed: 0,
            tile: true,
            inputs: &images,
            input_formats: &[OutputFormat::U16; 3],
            params: &parameters,
            resource: &|_| None,
            vars: &defaults,
        };
        let expected = output_precision::apply((definition.cook)(&context).unwrap().remove(0), OutputFormat::U16);
        let inputs =
            pipeline_inputs.map(|slot| slot.map(|slot| if slot == 0 { MaterialInput::Host(&source) } else { MaterialInput::Device(&results[slot - 1]) }));
        let (pass, kind) = MaterialPass::prepare(definition.id, &context, &inputs).unwrap();
        let (plane, stats) = executor.material_pass(&pass, &inputs, [128, 64], kind, OutputFormat::U16, None).unwrap();
        assert_eq!(stats.readback_bytes, 0, "an intermediate must remain on the device");
        if results.len() == 5 {
            assert_eq!(stats.input_upload_bytes, 0, "both RGBA inputs and the mask are already on the device");
            assert_eq!(stats.reused_input_bytes, 128 * 64 * (8 + 8 + 4));
        }
        cpu.push(expected);
        results.push(MaterialImage::new([128, 64], kind, OutputFormat::U16, plane, || None));
    }

    let side = 32;
    let last = results.last().unwrap();
    let thumbnail = last.plane.thumbnail(side).unwrap();
    let expected = cpu.last().unwrap().resize(side, side, true);
    assert!(last.ready_host().is_none(), "requesting a thumbnail must not read the full plane");
    assert_eq!(thumbnail.len(), (side * side * 4) as usize);
    assert!(thumbnail.into_iter().zip(expected.data()).all(|(byte, expected)| byte.abs_diff((expected * 255.0 + 0.5) as u8) <= 1));

    for image in &results {
        let downloaded = image.plane.download().unwrap();
        for (uv, bilinear, repeat) in [([-0.54, 1.24], false, false), ([0.43, 0.61], false, true), ([-0.001, 1.002], true, true), ([0.18, 0.71], true, false)] {
            let expected = materialcraft_nodes::sample_uniform(&downloaded, uv, OutputFormat::U16, bilinear, repeat);
            let (sample, bytes) = image.sample_uniform(uv, OutputFormat::U16, bilinear, repeat, None).unwrap();
            assert_eq!(sample.map(f32::to_bits), expected.map(f32::to_bits));
            let stride = if downloaded.is_gray() { 4 } else { 8 };
            assert_eq!(bytes, stride * if bilinear { 4 } else { 1 });
        }
        assert!(image.ready_host().is_none(), "reading texels must not populate the host plane");
    }

    for (image, expected) in results.iter().zip(&cpu[1..]) {
        let got = image.host().unwrap();
        assert_eq!(got.kind(), expected.kind());
        assert!(got.integer_sampling());
        let worst = got.data().iter().zip(expected.data()).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        assert!(worst <= 1.01 / 65535.0, "stored channel error {worst}");
    }
}

#[test]
#[ignore = "requires an admitted compute adapter"]
fn device_function_value_feeds_a_resident_pixel_function() {
    use materialcraft_core::{FunctionGraph, Value, ValueType};
    use materialcraft_nodes::function::{EvaluationContext, EvaluationState, FunctionScope, compile, compile_gpu_function};

    let executor = NativeFilters::new(true, None);
    let input = Image::gray(8, 8, |x, y| ((x + 3 * y) % 17) as f32 / 16.0).with_integer_sampling(true);
    let pass = MaterialPass::Blend { mode: 1, opacity: 0.39, alpha: false, color_blending: 0 };
    let sources = [Some(MaterialInput::Host(&input)); 2];
    let (source, _) = executor.material_pass(&pass, &sources, [8, 8], Kind::Gray, OutputFormat::U16, None).unwrap();

    let mut function = FunctionGraph::constant(Value::Float2([-0.17, 0.62]));
    let a = function.add("samplelum", &[function.output.unwrap()], Some(Value::Int2([0, 1])));
    let uv = function.add_constant(Value::Float2([0.71, 0.24]));
    let b = function.add("samplelum", &[uv], Some(Value::Int2([0, 2])));
    function.output = Some(function.add("add", &[a, b], None));
    let frame = EvaluationContext {
        scope: FunctionScope::ValueProcessor,
        position: [0.0; 2],
        size: [8.0; 2],
        images: &[],
        image_formats: &[OutputFormat::U16],
        tile: true,
        variables: &BTreeMap::new(),
    };
    let value_function = compile_gpu_function(&function, 0, &[], &frame, &[Some(([8, 8], Kind::Gray))], &BTreeMap::new(), None).unwrap();
    let (value, value_work) = executor.gpu_function(&value_function, &[source.as_ref()], GpuFunctionOutput::Value, None).unwrap();
    assert_eq!(value_work.reused_input_bytes, source.bytes());
    assert_eq!(value_work.readback_bytes, 0);

    let pixel = FunctionGraph::input("value", ValueType::Float);
    let pixel_frame = EvaluationContext { scope: FunctionScope::PixelProcessor, ..frame };
    let resident = BTreeMap::from([("value", (ValueType::Float, value_function.magnitude))]);
    let pixel_function = compile_gpu_function(&pixel, 0, &[], &pixel_frame, &[], &resident, Some(true)).unwrap();
    let (image, pixel_work) = executor
        .gpu_function(&pixel_function, &[value.as_ref()], GpuFunctionOutput::Image { size: [8, 4], kind: Kind::Color, format: OutputFormat::U16 }, None)
        .unwrap();
    assert_eq!(pixel_work.reused_input_bytes, 16);
    assert_eq!(pixel_work.readback_bytes, 0);

    let downloaded = [source.download()];
    let cpu_frame = EvaluationContext { images: &downloaded, ..frame };
    let Value::Float(level) = compile(&function, 0).unwrap().evaluate(&cpu_frame, &mut EvaluationState::default()).unwrap() else { panic!("expected a float") };
    assert_eq!(value.read_value().unwrap()[0].to_bits(), level.to_bits());
    let image = image.download().unwrap();
    let expected = output_precision::apply(Image::filled(8, 4, Kind::Color, [level, level, level, 1.0]), OutputFormat::U16);
    assert_eq!(image, expected.with_integer_sampling(true));
}

#[test]
#[ignore = "requires an admitted compute adapter"]
fn eligible_sibling_blurs_both_use_the_warm_device() {
    let executor = NativeFilters::new(true, None);
    let side = WARM_PIXELS.isqrt() as u32;
    let input = Image::gray(side, side, |x, y| ((x ^ y) % 256) as f32 / 255.0).with_integer_sampling(true);
    let filter = |reach| executor.execute(&input, &[BlurAxis { reach, horizontal: true, tile: true }], OutputFormat::U16, None).unwrap().0;
    let expected = [filter(7.5), filter(12.5)];
    let ready = std::sync::Barrier::new(2);

    let (first, second) = std::thread::scope(|scope| {
        let first = scope.spawn(|| {
            ready.wait();
            filter(7.5)
        });
        ready.wait();
        let second = filter(12.5);
        (first.join().unwrap(), second)
    });

    assert_eq!([first.data(), second.data()], [expected[0].data(), expected[1].data()]);
}
