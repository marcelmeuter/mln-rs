#ifndef MLN_NATIVE_TESTS_FRAMES_H
#define MLN_NATIVE_TESTS_FRAMES_H

// Frame demands and their results through the render fixture, for the render
// suites. The helpers that return a value assert, so a failure ends the case.
//
// A case that checks that something on the driver has not happened yet, such
// as a barrier that must still be pending, fences the driver first with a
// maintenance command such as mln_map_reduce_memory_use().
// That command runs after every work item that the driver already holds.
// Reducing memory use makes the map publish an update, so a case whose demand
// waits for one fences with mln_test_render_fence() instead.

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#include "maplibre_native_c.h"
#include "render.h"

#ifdef __cplusplus
extern "C" {
#endif

// Loads an empty style with no transition and waits for the runtime to apply
// it, so a demand has an update to render.
void mln_test_render_prepare_map(mln_map map);

// Every forced demand remains independent.
void mln_test_render_demand_forced(
  const mln_test_render_fixture* fixture, uint64_t token
);

// Services the fixture until a drain yields results and returns that batch.
// The caller releases it.
mln_render_frame_batch mln_test_render_wait_for_results(
  const mln_test_render_fixture* fixture
);

// Services the fixture until `count` results have arrived, over as many drains
// as they take, and copies them to `out` in order.
void mln_test_render_wait_for_result_list(
  const mln_test_render_fixture* fixture, size_t count,
  mln_render_frame_result* out
);

// Services the fixture until a rendered frame shows map update `generation` or
// a later one, taking every result up to it, for a case whose frames another
// party demands.
void mln_test_render_wait_for_update(
  const mln_test_render_fixture* fixture, uint64_t generation
);

// Drains frame results as mln_map_drain_frame_results() does, and
// records the drained batch's view for mln_test_render_batch_view().
mln_status mln_test_drain_frame_results(
  mln_map map, mln_render_frame_batch* out_batch,
  mln_diagnostic* out_diagnostic
);

// The borrowed view that the drain of `batch` returned, which stays valid
// until the batch's release. `batch` must come from
// mln_test_drain_frame_results().
mln_render_frame_batch_view mln_test_render_batch_view(
  mln_render_frame_batch batch
);

// Returns record `index` of `view`, stepping by its stride.
const mln_render_frame_result* mln_test_render_view_result(
  const mln_render_frame_batch_view* view, size_t index
);

mln_render_frame_result mln_test_render_batch_result(
  mln_render_frame_batch batch, size_t index
);

// Renders each update that the map publishes, one frame per batch of updates,
// until a frame shows the map settled, as mln_render_frame_result.mode
// describes. After it returns, no update reaches a demand until the case
// publishes one. The case drains the runtime's events only through this call
// meanwhile, and the call discards them.
void mln_test_render_until_idle(
  mln_runtime runtime, mln_map map, const mln_test_render_fixture* fixture
);

mln_acquired_frame mln_test_render_and_acquire(
  const mln_test_render_fixture* fixture, uint64_t token
);

// The size, scale factor, and slot of `frame`'s texture, which the frame
// must answer.
mln_acquired_frame_info mln_test_frame_info(mln_acquired_frame frame);

// The texture of `kind` that `frame` has, which the frame must answer.
mln_acquired_frame_texture_data mln_test_frame_texture(
  mln_acquired_frame frame, mln_acquired_frame_texture_kind kind
);

// The status that getting `frame`'s texture of `kind` returns.
mln_status mln_test_frame_texture_status(
  mln_acquired_frame frame, mln_acquired_frame_texture_kind kind
);

// Sends a rendered feature query to `map`'s driver as a fence: it runs after
// every work item that the driver already holds, and publishes no map update.
mln_status mln_test_render_fence(mln_map map, const mln_completion* completion);

// Expects the size in pixels that `info` reports to be the logical size times
// its scale factor, to the nearest pixel.
void mln_test_expect_physical_size(
  const mln_acquired_frame_info* info, uint32_t logical_width,
  uint32_t logical_height
);

// Releases `*frame` with no consumer synchronization, and expects the release
// to consume the handle.
void mln_test_render_release_frame(mln_acquired_frame* frame);

// Reads the fixture's latest frame back. On MLN_STATUS_OK, writes its image
// info to `out_info` and copies up to `capacity` bytes of its tightly packed
// pixels into `out_pixels`, which may be null. Otherwise returns the
// readback's terminal status and writes nothing.
mln_status mln_test_render_read_back(
  const mln_test_render_fixture* fixture, mln_texture_image_info* out_info,
  uint8_t* out_pixels, size_t capacity
);

#ifdef __cplusplus
}
#endif

#endif
