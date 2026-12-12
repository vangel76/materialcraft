# MaterialCraft GPU preview and cache history

Use this record when changing graph execution, FX-Maps, preview ownership, automation,
device lifetime or material storage. It collects observations from the native GPU work
through 12 December 2026. Preserve the observed failure cases even when the implementation
changes. Append a dated result when a finding changes, with the old and new revisions,
the workload, the evidence and the reason. Keep the original result available.

[Before and after PR 418](gpu-preview-replay.md#before-and-after-pr-418-12-december-2026) · [Replay and measurements](gpu-preview-replay.md) · [Control protocol](../control-protocol.md) ·
[Earlier resize and export reference](../optimization/brick-resize.md) ·
[Earlier Windows library, export and GPU study](../optimization/windows.md)

## How we got here

| Stage | Observation and decision | What a later change can break |
| --- | --- | --- |
| Resident filters and 2D handoff, `f7b28531` | Read the base blur plane in place. Pass device images through graph instances and draw resident 2D images on the presentation device. Check actual channel precision before reuse. | A display path can move pixels back to the host for zoom, sampling, screenshots or export. Check each caller. |
| GPU integration, `e3ef4a48`, [PR 418](https://github.com/storytold/materialcraft/pull/418) | Ported the GPU work onto MaterialCraft `66008fcf` with craft-libs `9a911790`. Covered FX-Map traversal and rasterization, image-reading functions, blends, warps and additional filters. | A GPU badge can conceal host work. Record graph calls, GPU operations inside instances, transfer directions and host preparation separately. |
| 4K recovery | A ten-second wait disabled the shared device. Bricks showed wrong colors at 4K, followed by 13 FX-Map errors back at 2K. Bound queued work in batches of roughly 256 MiB and scope waits to submissions. | An expired wait must leave subsequent valid work possible. Preserve real device loss as an error. Re-run a second edit after a failed or cancelled one. |
| Same-size seed change, `6b48f477` | Successful resizing still left a 21.64 s seed change with 30,689 MiB in use across the adapter. The published graph held old full images during the next cook. Release stale device-only intermediates on seed and size changes. | Weak history references alone cannot release a strongly owned plane. Protect selected ports, material sources, output nodes and mixed outputs. |
| Nested graphs, `06c1ef37`, accounting, `8cb7c92c` | Release nested results after their last active reader. Count distinct published planes. Bricks still retained 135 planes and 9.02 GiB at 4K in its main preview. | A graph-local reuse table, progress message or recovery closure can extend a buffer lifetime past its last consumer. |
| Selective retention, `6c952c0a` | Separate card images from full-resolution results. A repeated opacity edit initially reran 100 of 144 nodes because publishing the active document replaced its own dependency entry. Ignoring only an unreferenced self-copy reduced this to 8. | A real linked instance still needs invalidation. Test both a new self-copy and a changed library, plus undo, a replaced wire and a new connection. |
| Budgeted editor, `34de3e00` | Rank optional images by avoided work per byte. Reuse private GPU buffers and upload packed inputs without expanding all samples to floats. | Test both abundant memory and forced eviction. A fast cache hit is useless if it carries stale pixels or displaces required working storage. |
| Node coverage and program reuse, `6816b03d` to `59eb5416` | Moved more normalized blends, blur paths, transforms, Distance, scaled gradients and resource compositing to the device. Shared immutable function code, FX-Map traversal templates and pixel pipelines across cooks. The Bricks 4K Warp median fell from 2,418 to 477 ms. Blend rose from 63 to 76 ms. | [Replay the same edits](gpu-preview-replay.md#node-coverage-and-program-reuse-12-december-2026). Check nested host image work and changed output sets. Keep slower edits and cache misses in the record. |
| Interactive 3D default, `d5df1a42` | New editor views skip mesh displacement unless a saved view requests it. Explicitly enable it to reproduce the earlier measurements. | A saved default must survive reopening. The 4K run without displacement had a zero cache allowance before a slow opacity edit. Measure cache state before blaming the view. |

## Ownership and the last reader

1. Trace the real owner before changing a limit. The `session.resources` history budget
   covers CPU data. History holds weak references to live device results. The editor,
   material preview, outstanding submissions, upload reuse, queues and driver can each
   keep separate allocations alive. A 2048 MiB history limit cannot enforce a VRAM limit.
2. Count active incoming edges after switch pruning. A parallel reader finishes when its
   result is published under the scheduler lock. Starting its job cannot release inputs.
   Keep the outputs requested by a nested caller. Drop both the node result's full plane
   and the local reuse entry when the last eligible consumer finishes.
3. Full material channels, selection and the 2D target take priority. Cards use GPU
   RGBA8 pictures up to 96 × 96. Preserve original size, kind, output port and result key.
   A card may satisfy display reuse only. Reconstruct full pixels from the matching
   immutable document and sampling state. Check revision and cancellation at publication.
4. On an edit, walk backwards from changed or requested results to unchanged full
   ancestors. Reuse untouched cards. Compare authored parameters, bindings, functions,
   seed, size, input images and dependency identity. Moves and labels alone should leave
   the working set intact. Invalidate conservatively for ambiguous graphs or changed context.
5. Check every alias. The viewport can still own an encoder awaiting submission. Only
   recycle private scratch after its last read has been submitted to the same queue.
   The blur and gray filter pool holds at most two buffers matched by exact size within
   16 MiB per device. A published output never enters this pool.

Relevant code lives in [reader accounting](../../crates/eval/src/readers.rs),
[document comparison](../../crates/eval/src/preview_delta.rs),
[card replay](../../crates/eval/src/editor_preview.rs),
[editor publication](../../crates/ui-egui/src/cook.rs) and
[scratch ownership](../../crates/render/src/compute/scratch_planes.rs).

## How the editor chooses images

The native forced GPU editor ranks inputs, bitmaps, graph instances, branches with at
least two distinct consumers and immediate inputs to selected or edited nodes. The
identity of a sample material or node never affects the decision. For Bricks, inspect
Moisture Noise, BnW Spots 2, Warp 4, Fractal Sum Base and Blend 122 as examples.

The initial heuristic estimates reconstruction time using available device timing,
otherwise measured node time or previous scheduling time for a hit. It divides shared
upstream cost among active edges and stops propagating through completed retained
inputs. Higher fan-out increases the weight logarithmically. Immediate inputs to an
edit or selection receive an extra weight for the next slider change. Divide by the
actual device plane bytes. Evict the lowest scores until the optional images fit.
The estimate depends on execution order and timing. It does not measure future edit
probability or guarantee an optimal set. Keep those assumptions visible when tuning.

The [budget](../../crates/eval/src/preview_cache.rs) reserves 768 MiB plus four
full-size RGBA32F working images. Optional graph storage gets at most one third of
remaining free space and one fifth of total memory above 3 GiB. Clamp both at zero.
These values are starting heuristics. Retained uploads and reusable scratch share
a separate allowance of one eighth of the preview budget. Check the effective
upload limit when profiling. Required images, small cards, active work and
allocator reservations have separate lifetimes.

### Regression checks from the review of #418

- Reduce free memory during a cook. Keep a plane charged until its last optional
  owner releases it. If thumbnail generation fails, skip that plane and continue
  eviction. Report the excess even when the effective budget reaches zero.
- Hold a sampled scalar after dropping the graph. In forced GPU mode the scalar
  must release the sampled texture. A captured CPU retry can keep that entire
  branch alive outside the budget.
- Change an exposed argument or caller image while keeping the document fixed.
  Compare against a fresh cook and replay a thumbnail from the previous revision.
- Display an F16 or F32 FX-Map, sample one pixel and compact the card. RGBA float
  planes use four words per pixel. Reinterpreting them as two packed words
  corrupts colors. Only the requested texel needs to cross to the host.
- Replace several 4K maps together. Drop obsolete map textures before creating
  any replacements. Save during a render and check that export retains the frame
  visible at the click while the editor continues to respond.
- Run a short blur, cancel an in-flight readback and retry on the shared device.
  Submission completion and map callback delivery can occur on different threads.

The [sampler](../../crates/render/src/compute/preview_memory.rs) runs off the UI
thread. It matches NVIDIA PCI device IDs through the system GPU utility on Windows
and Linux, and AMD device IDs through Linux sysfs. For identical adapters use the
lower reading. Missing or expired telemetry at cook start uses a conservative estimate
based on the allocator reservation and caps optional graph images at 128 MiB.
A storage binding limit cannot tell us available memory. Recheck pressure during work
and on existing editor frames. A lower budget can discard optional planes between edits.
This is a best-effort policy. Confirm actual peak residency on a 4 GiB adapter before
claiming support there.

## Paths and evidence worth preserving

- The forced GPU path avoids keeping an entire input chain for deferred CPU recovery.
  Automatic mode has a different recovery contract. Check an unsupported operation,
  a driver error, cancellation and re-entry. Keep the CPU implementation as the
  independent output reference.
- FX-Map control, image reads and rasterization need separate route checks. Record
  ordering, seed, nested calls, input image identity, overlay order, precision and
  tiling. The host still prepares shaders and work lists. A graph instance reported
  as CPU can contain GPU filters. A dispatch count alone cannot show transfer cost.
- Packed host U8 and U16 inputs to compatible material passes use a quarter and half
  of float channel storage respectively, before word padding. Check gray, color,
  masks, odd widths, actual backing precision, normalized rounding and reuse of older
  float uploads. Blur, warp and atlas inputs can still use floats. Avoid blanket
  conversion of intermediate values to half precision.
- Small edits and seed changes answer different questions. On the earlier Bricks
  run a Warp 4 edit needed 98 evaluations after compaction versus 69 before. Its
  4K cook still fell from 2.00 s to 1.75 s. Measure elapsed time and retained bytes
  alongside hit counts. Track cold, warm and repeated edits separately.
- A low interactive resolution can change sampling, filtering and absolute-size
  subgraphs. Compare against a reference at **each** size. Verify final full-resolution
  export independently. Future tiled baking needs explicit handling of neighborhoods,
  wrap boundaries, displacement, FX-Map stamps and global reductions. No tiled editor
  execution was assumed in these observations.

## FX-Map lessons for a refactor

The [traversal generator](../../crates/nodes/src/pattern/gpu_traversal.rs) derives
stack storage from the graph. The device carries traversal state across dispatches.
Splitting a deep graph into independent roots can change the random stream, the
variables inherited by children and the order in which stamps overlap. Keep routing
visits even when they emit no shape. For streamed accumulation, preserve unsaturated
values across batches until the operation's specified conversion point.

The [device traversal](../../crates/render/src/compute/fx_map_traversal_device.rs)
uses sampled image slots and their actual formats. It still reads blocks of draw
records back to the host. Distinguish those bytes from image downloads. If the
pipeline changes, account for the original source image, function inputs, atlas,
records and raster output independently. A smaller host transfer can coexist with
higher device copy traffic. Count both.

Replay the [device tests](../../crates/render/src/compute/fx_map_device.test.rs)
for a branch reading resident image properties, a loop feeding a later property,
a deep traversal split across dispatches, overlapping branches sharing random draws
and streamed unsaturated accumulation. Include empty and rectangular images. For
shader reuse, vary constants and input identity independently of program structure.
A reusable program cannot authorize reuse of pixels from another graph revision.

## Finding remaining host work in a preview

Inspect `session.inspect` after the editor publishes a cook. Read
`previewWork.hostImageOperations` by definition, including nested graphs. A graph
instance, a disabled node or a connected output can forward a device plane without
dispatching its own shader. Counting every row marked `cpu` in the tree overstates
the cost of these bridges. Cached nodes do no new image work. Look at
`previewWork.gpuOperations`, `dispatches`, `inputUploadBytes` and `readbackBytes`
alongside the host counts. One filter can issue several dispatches.

An empty host image count does not establish zero CPU time or zero transfers.
Host graph scheduling, input decoding, shader setup, some value expressions and
FX-Map draw records still matter. Counted bytes cover the instrumented operations.
Check publication, thumbnails and display transfers separately. Test normalized
inputs and floating-point inputs independently. Keep the CPU reference for
unsupported formats, resource limits and unavailable devices.

For mixed resolutions, determine which sampler the node uses before sharing code.
A decoded linear bitmap or SVG uses continuous weights. A stored bitmap can have
multiple rounded intermediate levels. A Curve or Gradient Map can amplify a one-bit
change in a resized input into a different table tap. Test both a 2 by 2 enlargement
and a 3 to 1 box reduction across adjacent black and white stops. Include aliased
inputs, grayscale against color, transparency with hidden RGB and odd dimensions.
For Distance, compare equal-distance ties and wraparound with the same jump order.

## Reusing compiled programs across edits

Keep program storage separate from the preview image budget. The process shares
bounded caches for function instructions (16 MiB), FX-Map traversal templates
(8 MiB), GPU function programs (4 MiB) and pixel shader programs (2 MiB).
These are accounting limits for retained entries. An active cook can hold an
evicted entry until its last use. Device pipelines stay with their device.
Alternating pixel programs can reuse up to 32 compiled pipelines per device.

To test reuse, alternate two graphs and return to the first. Change seed, image
identity and uniform values independently. Confirm that the program is reused
where its structure permits and each execution reads the new bindings. Then
change an embedded literal, resolved call, input format or function body and
check the result against a fresh compilation. Include cache eviction with a live
borrower. Retaining an image or graph through the program cache would defeat
the last-reader release policy.

## Open regressions and coverage

The opt-in test `worker_publishes_matching_mixed_previews_after_edit_and_undo` failed
the exact 2K normal-map comparison on the GPU integration, selective-cache and
budgeted builds. The earlier dependency-only build passed. All three GPU builds
emitted identical arrays for each side of the comparison.
4,276 of 4,194,304 pixels differed from the CPU reference by at most 0.00001526 in
one RGB channel. Alpha matched. Preserve the exact comparison and investigate the
first differing operation. Matching means or screenshots cannot close this issue.

Track low-memory hardware, simultaneous editor and external GPU workloads, non-NVIDIA
drivers, full exported maps, linked multi-graph projects, and device recovery separately.
The original native UI suite also had six failures reproduced on the dependency-only
baseline `af63c629`. Recheck these when touching the corresponding paths.

- `properties::input::tests::a_tenth_step_shows_one_decimal_in_a_vector_slider`
- `properties::input::tests::exposed_sliders_apply_step_and_allow_values_outside_soft_limits`
- `properties::node::tests::a_parameter_slider_shows_the_decimals_of_its_step`
- `properties::node::tests::instance_properties_show_current_source_values_and_local_overrides`
- `numeric_input::a_negative_decimal_can_be_typed_across_frames`
- `view2d::select_output_switches_between_the_graph_outputs`
