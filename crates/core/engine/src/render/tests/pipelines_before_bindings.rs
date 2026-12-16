//! A frame makes a pipeline of a shader before the shader's bindings, so a
//! backend can learn what the shader reads from the pipeline
//! ([`Gpu::create_bindings`](mln_gfx::gpu::Gpu::create_bindings)).

use std::sync::Arc;

use mln_style::size::Size;

use super::{TestRenderer, style_of, update_parameters};
use crate::camera::transform::Transform;
use crate::camera::{CameraOptions, ConstrainMode};
use crate::map::MapMode;
use crate::render::events::{RenderMode, RendererEvent};

const STYLE: &str = r#"{
    "version": 8,
    "transition": {"duration": 0},
    "sources": {
        "shapes": {
            "type": "geojson",
            "data": {"type": "Polygon", "coordinates": [[[-60, -60], [60, -60], [60, 60], [-60, 60], [-60, -60]]]}
        }
    },
    "layers": [
        {"id": "background", "type": "background", "paint": {"background-color": "white"}},
        {"id": "fill", "type": "fill", "source": "shapes", "paint": {"fill-color": "blue"}},
        {"id": "line", "type": "line", "source": "shapes", "paint": {"line-width": 4}}
    ]
}"#;

#[test]
fn a_frame_makes_a_shaders_pipeline_before_its_bindings() {
    let pool = crate::exec::pool::Pool::local();
    let mut renderer = TestRenderer::new(Size::new(256, 256), &pool);
    let mut transform = Transform::new(ConstrainMode::HeightOnly);
    transform.resize(Size::new(256, 256)).unwrap();
    transform.jump_to(&CameraOptions { zoom: Some(2.0), ..Default::default() });
    let parameters =
        Arc::new(update_parameters(Arc::new(style_of(STYLE)), transform.view().clone(), MapMode::Continuous));
    let mut full = false;
    for _ in 0..10 {
        full = renderer.frame(&parameters).into_iter().any(|event| {
            matches!(event, RendererEvent::RenderFrameFinished { mode: RenderMode::Full, error: None, .. })
        });
        if full {
            break;
        }
        pool.run_all();
    }
    assert!(full, "the frames never drew the whole map");
    let bound = renderer.gpu.bound();
    assert!(!bound.is_empty(), "the frames made no bindings");
    let unpiped: Vec<_> = bound.iter().filter(|(_, piped)| !piped).map(|(label, _)| label).collect();
    assert!(unpiped.is_empty(), "bindings made before a pipeline of their shader: {unpiped:?}");
}
