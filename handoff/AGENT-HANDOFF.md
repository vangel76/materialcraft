# MaterialCraft GPU work: handoff for the next agent (2026-12-11)

You continue the MaterialCraft performance work on behalf of the GitHub user **vangel76**. This file is self-contained. Read all of it before you touch code.

## 1. Who you work for and the house rules

- The user writes German. Answer in German, short and direct. Write every GitHub text (commits, PRs, comments) in English, first person singular ("I", never "we").
- **No AI attribution anywhere.** That means no `Co-Authored-By`, no "Generated with" footer and no mention of AI in commits, PRs or comments. This overrides any tool default.
- **Never name the reference app** that MaterialCraft and TextureCraft follow, in code, comments, issues or PRs. Say "the reference app".
- Do not push, open PRs, close or reopen PRs, or request CodeRabbit unless the user asks. One push per PR per round. Never force push. No stacked PRs; an exception is this local integration branch, which is not a PR.
- Never stop servers or processes you did not start.
- No `cargo clean`. Keep cargo targets outside the clone (`CARGO_TARGET_DIR`). Build with `-j 16` and wrap memory-heavy runs in `systemd-run --user --scope -p MemoryMax=28G --`.
- Do not search the whole home directory or network mounts.
- No polling loops or crons. The user tells you when to look again.
- A question from the user is not an order. Answer, recommend, wait for "go".
- **Benchmark the full desktop app**: the metric is how long until the user sees the result in the 2D and 3D views. Never benchmark with the CLI alone; the CLI has no 3D view and comes last. Always hand the user a folder with a runnable build.
- Maintainer: **chasse20** is the MaterialCraft maintainer and expert. His specs are the default. You may propose better ideas; the user decides.
- Project rule (AGENTS.md): for rendering, effects and other parallel work, use the GPU whenever the app can run it there, through the existing GPU path, and keep intermediate data on the device.

## 2. Repositories and branches

- App: `storytold/materialcraft` (remote `upstream`). The user's fork is `vangel76/materialcraft` (remote `origin`).
- Library: `storytold/craft-libs`. MaterialCraft pins it by git rev in `Cargo.toml`.
- On the fork:
  - `perf/value-processor-resident-sampling`, head **b04462bc**: all GPU work, integrated. Local only; there is no PR.
  - `wip/gpu-handoff-2026-12-11`: b04462bc plus a `handoff/` folder. It holds this file, older notes, two test materials and the scripts.
- The work is stacked on two unmerged PRs by chasse20:
  - **materialcraft #400**, merged in at head a6c3fb72;
  - **craft-libs #7139**, pinned at 5171991. Its live head has since moved to 5eae9320. Re-merge both when they change; they may have been merged upstream since.
- Version pins:
  - egui stays at c4550042, because craft-libs checks `craft::egui_fork::REV`;
  - winit stays at 3fd7ae64.

### History of the integration branch

1. `0d3e97c0`: resident device images and resident warps (earlier rounds).
2. `48270294`, `ca7e5934`: Blur reads level 0 in place, so `deviceCopyBytes` is 0. This needs an adapter with at least 5 storage buffers per stage; 4-slot adapters keep the copy variant.
3. `c65e6a45`: merge of #400 a6c3fb72. chasse20's single settings buffer with per-pass offsets was adapted: the stride is aligned for 48-byte settings and a separate pass counter tracks the offsets.
4. `dea91fe4`: craft-libs pin 5171991.
5. `628ca4b8`: restored the screenshot text "that view has not drawn anything yet".
6. `b04462bc`: merge of `perf/view2d-gpu-preview` (7368e700).
   - The 2D view draws resident outputs on the window's device without a host readback. A compute pass writes into an Rgba8Unorm native egui texture: `RasterDisplay::provided` for the single view, `RasterDisplay::painted` with a Repeat sampler for the tiled view.
   - Only the histogram, Copy, Save and screenshots read the image back, on request.
   - New files:
     - `crates/render/src/image_display*`;
     - `crates/ui-egui/src/view2d/{device_display,device_picture,shown_image,texel_probe,texel_read}.rs`.

## 3. Design facts you must keep

- Device images stay resident between nodes. A busy GPU executor waits; it never falls back to the CPU. With a cancel flag, the wait polls every 2 ms (chasse20's change).
- `graph.cook` returns `gpuOperations`, `gpuDispatches` and `gpuTransfers`. `gpuTransfers` holds `inputUploadBytes`, `reusedInputBytes`, `deviceCopyBytes` and `readbackBytes`.
- `ui.inspect` on the desktop control channel returns `cooking`, `cookProgress`, `render3dBackend`, `render3dBusy`, `render3dFrames`, `fps` and `uiMs`.
- Protocol documentation: `docs/control-protocol.md`.

## 4. Build, test, run

```
export CARGO_TARGET_DIR=<fast disk>/cargo-targets/materialcraft/<name>
export CRAFT_FONTS_DIR=<checkout of storytold/craft-fonts at c1db6d1a8ed772191241c3d185e2104be84d8691>
export CRAFT_FONTS_REQUIRED=1
systemd-run --user --scope -p MemoryMax=28G -- cargo build --release -j 16 -p materialcraft -p materialcraft-cli
```

- **craft-fonts:** a sparse checkout is enough: `fonts/latin-manifest.txt`, `fonts/liberation-mono/LiberationMono-Regular.ttf` and `OFL.txt`. Without `CRAFT_FONTS_DIR`, any package with spline_tools nodes fails to save with "Cannot save missing resource courier_new".
- **Tests:**
  - Prefix test runs with `timeout 1800 env -u DISPLAY -u WAYLAND_DISPLAY DBUS_SESSION_BUS_ADDRESS=disabled: LC_ALL=C.UTF-8 LANG=C.UTF-8`. A German locale breaks 4 slider tests ("1,0").
  - GPU device tests need `VK_DRIVER_FILES=/usr/share/vulkan/icd.d/nvidia_icd.json WGPU_BACKEND=vulkan` and `--test-threads=1`. The NVIDIA 620.85.02 driver hangs in `vkDestroyDevice` when tests open devices in parallel.
- **Known failures, not ours:**
  - `view2d::select_output_switches_between_the_graph_outputs`
  - `resolution::selecting_4k_cooks_and_displays_4k_material_maps`
  - `control::tests::view_screenshot_encodes_the_shown_pixels`
- **Repo checks:** fmt, clippy, `cargo xtask layers`, `panic_hunt`, wasm.
- **Run the app:** `materialcraft --control <port> <file>` with `MATERIALCRAFT_CONTROL_TOKEN` (64 hex characters) and `MATERIALCRAFT_SBS_DIR=<repo>/assets/sbs`. JSON lines: `auth`, then `command.run {id, params}`, `ui.inspect`, and so on. `handoff/all-nodes/ctl.py` wraps this.
- **Do not call `session.inspect` on a large graph from the control channel.** It cooks the whole graph synchronously on the UI thread and freezes the window (finding 3 below).

## 5. Benchmarks so far

Weathered Copper Panels, 50 nodes, RTX 5090, Vulkan, 8 threads. CLI batch, mean of 2 runs:

| Build | 4K fresh | 4K edit | 2K fresh | 2K edit |
|---|---|---|---|---|
| 0.5.0 release | aborts | aborts | 7.68 s | 7.64 s |
| 87e4f2ee CPU | 15.83 s | 15.84 s | 3.85 s | 3.81 s |
| 87e4f2ee Vulkan | 3.30 s | 2.96 s | 1.39 s | 0.78 s |
| 0d3e97c | 0.86 s | 0.70 s | 410 ms | 268 ms |
| ca7e593 | 0.84 s | 0.70 s | 395 ms | 263 ms |
| b04462bc | 0.87 s | 0.70 s | 380 ms | 275 ms |

- b04462bc at 4K: peak RAM 1724 MiB, 41 of 50 nodes on the GPU, upload 98 MiB, readback 532 MiB, `deviceCopyBytes` 0. Exports are byte-identical to 0d3e97c.
- **Desktop app, b04462bc, one run.** Measured with `handoff/all-nodes/gui_bench.py`, from process start to idle with a 3D frame:
  - open 3.3 s;
  - Weathering edit until a new frame: 0.73 s;
  - UI frame 6 ms;
  - RSS 1353 MiB.

  Future comparisons must use this desktop method.
- **2D view:** 4K gray now downloads 0 bytes at 1.6–4.8 ms per frame. Before, it read back 64 MiB (43.5 ms first, then about 17 ms) and spent 52 ms in `display_pixels`.

## 6. Test materials

- `handoff/Weathered-Copper-Panels.mcraft`: 50 nodes, the benchmark material. It exposes `weathering`.
- `handoff/Ivory-Marble-Atelier.mcraft`: 584 nodes, built by `handoff/all-nodes/build.py` through the control channel. It has two parts:
  - The core is a bright ivory marble tile material that uses all 28 atomic nodes: tiles, mosaic, gold star inlays, veins, an "ATELIER" engraving, dust, leaks and scratches. Its outputs are Base Color, Normal, Roughness, Metallic, Height, AO and ORM. It exposes `weathering`. Bitmap and SVG are placed but have no resource.
  - The gallery holds the other 503 material-canvas library nodes, one frame per category. Their image inputs are wired from the core's height, base colour and normal; the input types come from `instance-inputs.json`, parsed from the SBS files.

## 7. Findings from the all-nodes material: the work to do next

1. **FX-Map patterns are evaluated serially on one CPU core.**
   - The stack sits in `materialcraft_nodes::pattern::evaluation::evaluate`, called from `cook_node` on the preview cook thread.
   - Cost scales with stamp count, not pixels. At a 4×4 graph size, 255 of 584 nodes cooked in 121 s, then single nodes took over 25 s each.
   - Many library nodes are FX-Maps inside: tile generator and sampler, splatters, shape splatter, many noises and grunges.
   - Only grayscale FX-Maps with built-in stamps run on the GPU today.
   - **Recommended next task, not yet approved by the user:**
     - Move FX-Map stamping to the GPU, extending the existing GPU FX-Map path to colour, image-input stamps and the remaining pattern types.
     - Where the CPU must stay, evaluate quads in parallel.
     - Measure with the desktop app on Ivory-Marble-Atelier and Weathered Copper.
2. **The UI thread spends about 90 % of its time in `materialcraft_ui_egui::properties::graph::show`**, mostly in `free()`, when the graph has 584 nodes. The UI runs at 14–23 fps. Cache what it builds and rebuild only when the graph changes.
3. **`session.inspect` over the desktop control channel cooks synchronously on the UI thread.** The call is `cook_if_dirty` at `crates/ui-egui/src/control.rs:708`. It ignores `cookHold` and froze the window for minutes. It should read the cooker's current state instead.
4. Saving fails without the fallback font (see section 4). This is a build-setup issue, but the error is harsh for local builds.

Other open items from the earlier handoff:
- **Item 3:** remaining node and variant gaps for the GPU. See `handoff/GPU-NODE-COVERAGE.md`; 9 of 50 nodes in Weathered Copper still run on the CPU.
- **Item 4:** scale by memory demand and tiling.

## 8. Earlier reviews of chasse20's PRs

On materialcraft #400 and craft-libs #7139 I posted three COMMENT reviews each: bugs, speed and small points. The review ids are 6290227827/6290228176, 6290298292/6290298531 and 6290356143/6290356471. Check whether chasse20 answered before you merge his new heads.

## 9. First steps for you

1. Check out `wip/gpu-handoff-2026-12-11`. Read `handoff/MATERIALCRAFT-GPU-HANDOFF.md` and `handoff/GPU-NODE-COVERAGE.md`.
2. Check the live heads of materialcraft #400 and craft-libs #7139, and upstream main. Merge them in if they moved.
3. Build the desktop app with fonts as in section 4. Open both test materials and confirm the findings in section 7.
4. Ask the user for "go" on the FX-Map GPU work (finding 1). Then implement it, test it (device tests serial) and benchmark it in the desktop app. Give the user a runnable build folder and a comparison table.
