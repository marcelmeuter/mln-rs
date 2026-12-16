//! A layer that blends in the shader draws onto a frame whose depth and
//! stencil draw only with its target's color, as a window's or a canvas's do.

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
        {"id": "fill", "type": "fill", "source": "shapes", "paint": {"fill-color": "blue", "fill-layer-blend": "multiply"}}
    ]
}"#;

#[test]
fn a_shader_blend_draws_onto_a_frame_of_a_windows_attachments() {
    let pool = crate::exec::pool::Pool::local();
    let mut renderer = TestRenderer::with_window_attachments(Size::new(256, 256), &pool);
    let mut transform = Transform::new(ConstrainMode::HeightOnly);
    transform.resize(Size::new(256, 256)).unwrap();
    transform.jump_to(&CameraOptions { zoom: Some(2.0), ..Default::default() });
    let parameters =
        Arc::new(update_parameters(Arc::new(style_of(STYLE)), transform.view().clone(), MapMode::Continuous));
    let mut full = false;
    for _ in 0..10 {
        for event in renderer.frame(&parameters) {
            if let RendererEvent::RenderFrameFinished { mode, error, .. } = event {
                assert_eq!(error, None, "the frame's error");
                full = mode == RenderMode::Full;
            }
        }
        if full {
            break;
        }
        pool.run_all();
    }
    assert!(full, "the frames never drew the whole map");
}
