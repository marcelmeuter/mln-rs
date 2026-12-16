//! The shaders read the pixel ratio from the frame's paint parameters, so
//! a new ratio reaches them without new shaders.

use std::sync::Arc;

use mln_gfx::shaders::layer_ubo::GlobalPaintParamsUBO;
use mln_style::size::Size;

use super::{TestRenderer, style_of, update_parameters};
use crate::camera::ConstrainMode;
use crate::camera::transform::Transform;
use crate::map::MapMode;
use crate::render::update_parameters::UpdateParameters;

const STYLE: &str = r#"{"version": 8, "sources": {}, "layers": [{"id": "background", "type": "background", "paint": {"background-color": "white"}}]}"#;

#[test]
fn a_new_pixel_ratio_reaches_the_paint_parameters_without_new_shaders() {
    let style = Arc::new(style_of(STYLE));
    let mut renderer = TestRenderer::new(Size::new(64, 64), &crate::tests::pool());
    let mut transform = Transform::new(ConstrainMode::HeightOnly);
    transform.resize(Size::new(64, 64)).unwrap();
    let parameters = |pixel_ratio: f32| {
        Arc::new(UpdateParameters {
            pixel_ratio,
            ..update_parameters(Arc::clone(&style), transform.view().clone(), MapMode::Continuous)
        })
    };
    // The paint parameters' pixel ratio that the last frame wrote.
    let written_pixel_ratio = |renderer: &TestRenderer| {
        let buffer = renderer.renderer.paint_params_buffer().expect("the paint parameters' buffer");
        let bytes = renderer.gpu.buffer_bytes(buffer).expect("the buffer's bytes");
        bytemuck::pod_read_unaligned::<GlobalPaintParamsUBO>(&bytes[..size_of::<GlobalPaintParamsUBO>()]).pixel_ratio
    };

    renderer.frame(&parameters(1.0));
    let shaders = renderer.gpu.shaders_made();
    assert!(shaders > 0, "the first frame made the background's shaders");
    assert_eq!(written_pixel_ratio(&renderer), 1.0);

    for pixel_ratio in [2.0, 1.5] {
        renderer.renderer.set_pixel_ratio(pixel_ratio);
        renderer.frame(&parameters(pixel_ratio));
        assert_eq!(written_pixel_ratio(&renderer), pixel_ratio);
        assert_eq!(renderer.gpu.shaders_made(), shaders, "at {pixel_ratio}");
    }
}
