//! A plugin layer's `build_tile_geometry` over the C Plugin ABI: empty builds,
//! `MLN_STATUS_UNSUPPORTED`, and errors are isolated to the plugin layer so
//! other layers on the same tile still draw.

use mln_plugin::{
    EvaluateCx, EvaluatedLayer, Evaluation, LayerDesc, LayerInput, LayerInstance, LayerPlugin, RenderPasses, Result,
    TileBuildCx, TileGeometryBuilder,
};

use crate::common::{CMapHost, RegistryBuilder};

/// What a build of a tile's geometry returns.
type Build = fn() -> Result<()>;

struct GeometryPlugin {
    built: Build,
}

struct GeometryInstance;

impl LayerPlugin for GeometryPlugin {
    type Instance = GeometryInstance;

    fn desc(&self) -> LayerDesc<'_> {
        LayerDesc { name: "org.maplibre.test-geometry-layer", input: LayerInput::GeometryTiles, ..LayerDesc::default() }
    }

    fn create_instance(&self, _evaluated: EvaluatedLayer<'_>) -> Result<GeometryInstance> {
        Ok(GeometryInstance)
    }

    fn build_tile_geometry(&self, _cx: &mut TileBuildCx<'_>, _out: &mut TileGeometryBuilder<'_>) -> Result<()> {
        (self.built)()
    }
}

impl LayerInstance for GeometryInstance {
    type TileResources = ();

    fn evaluate(&mut self, _cx: EvaluateCx<'_>) -> Evaluation {
        Evaluation::passes(RenderPasses::TRANSLUCENT)
    }
}

const STYLE: &str = r##"{
  "version": 8,
  "center": [0, 0],
  "zoom": 0,
  "sources": {
    "shapes": {
      "type": "geojson",
      "data": {
        "type": "Feature",
        "properties": {},
        "geometry": {
          "type": "Polygon",
          "coordinates": [[[-60, -60], [60, -60], [60, 60], [-60, 60], [-60, -60]]]
        }
      }
    }
  },
  "layers": [
    {
      "id": "built-in-fill",
      "type": "fill",
      "source": "shapes",
      "paint": { "fill-color": "#00ff00" }
    },
    {
      "id": "geometry",
      "type": "org.maplibre.test-geometry-layer",
      "source": "shapes"
    }
  ]
}"##;

#[test]
fn plugin_tile_geometry_empty_unsupported_and_error_do_not_blank_sibling_layers() {
    let cases: [Build; 3] = [
        || Ok(()),
        || Err(mln_plugin::Error::unsupported("build_tile_geometry not implemented")),
        || Err(mln_plugin::Error::invalid_state("plugin geometry failure")),
    ];
    for built in cases {
        let mut builder = RegistryBuilder::with_builtins().expect("RegistryBuilder::new");
        builder.register_layer(GeometryPlugin { built }).expect("register_layer");
        let registry = builder.build().expect("build registry");
        let host = CMapHost::new(&registry, 64, 64);
        host.set_style_json(STYLE);
        host.render_still();
        let center = host.read_image().pixel(32, 32);
        assert_eq!(center, [0, 255, 0, 255], "built-in sibling layer must still render on the tile");
    }
}
