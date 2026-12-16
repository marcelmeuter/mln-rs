// A process that exits while a GeoJSON source prepares its data on MapLibre's
// background threads, with newer data waiting behind it.
// See probe.h.

#include "probe.h"

int main(void) {
  probe_start();
  const mln_map map = probe_create_map(probe_create_runtime());
  PROBE_AWAIT(
    "loading a style", mln_map_set_style(
                         map,
                         PROBE_JSON_DOCUMENT(
                           MLN_JSON_DOCUMENT_KIND_TEXT,
                           "{\"version\":8,\"sources\":{},\"layers\":[]}"
                         ),
                         &completion, NULL
                       )
  );
  PROBE_AWAIT(
    "adding a GeoJSON source",
    mln_map_add_style_source_json(
      map, mln_buffer_view_from_cstr("points"),
      mln_buffer_view_from_cstr(
        "{\"type\":\"geojson\",\"data\":{\"type\":\"FeatureCollection\","
        "\"features\":[]}}"
      ),
      &completion, NULL
    )
  );
  for (int index = 0; index < 10; index += 1) {
    probe_require(
      mln_map_set_geo_json_source_data(
        map, mln_buffer_view_from_cstr("points"),
        PROBE_JSON_DOCUMENT(MLN_JSON_DOCUMENT_KIND_TEXT, probe_points_json),
        &probe_discarding_completion, NULL
      ),
      "setting GeoJSON data"
    );
  }
  return 0;
}
