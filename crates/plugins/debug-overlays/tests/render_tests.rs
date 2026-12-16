//! The layer plugins' render tests (render-tests/), which expect the same
//! images on every backend, through tools/render-test's runner with the
//! built-in types and both plugins.

fn run(name: &str, tile_worker_codec: usize) {
    let (built, tmp) = (env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"));
    assert!(
        render_test::crate_tests_pass(built, tmp, name, tile_worker_codec, |builder| {
            let () = builder.add_layer_plugin(mln_debug_overlays::CollisionBoxesPlugin::new())?;
            builder.add_layer_plugin(mln_debug_overlays::TileBoundariesPlugin::new())
        }),
        "debug-overlays render tests failed (tile_worker_codec={tile_worker_codec})"
    );
}

#[test]
fn render_tests() {
    run("debug_overlays_render_tests", 0);
}

#[test]
fn render_tests_through_the_codec() {
    run("debug_overlays_render_tests_through_the_codec", 2);
}
