//! The WGSL of the circles' programs.

use mln_engine::draw::ground::wgsl::ground_visibility;
use mln_engine::draw::rows::wgsl::feature_rows;
use mln_gfx::shaders::source::WgslSource;

/// The row's layout, which a draw bakes into its pipeline: how many quads a
/// row has, and where each property's values are in it (`ROW_<NAME>`), or
/// `NOT_IN_ROW` where the property takes the layer's value. The draw's key
/// sets those of its layout (`layer::circle_rows`), which the stages
/// test for whether the property varies by feature.
macro_rules! row_constants {
    () => {
        r"
override ROW_QUADS: u32 = 1u;
override ROW_COLOR: u32 = 0xffffffffu;
override ROW_RADIUS: u32 = 0xffffffffu;
override ROW_BLUR: u32 = 0xffffffffu;
override ROW_OPACITY: u32 = 0xffffffffu;
override ROW_STROKE_COLOR: u32 = 0xffffffffu;
override ROW_STROKE_WIDTH: u32 = 0xffffffffu;
override ROW_STROKE_OPACITY: u32 = 0xffffffffu;
override ROW_TRANSLATE: u32 = 0xffffffffu;
"
    };
}

/// The vertex stage, which reads the rows as `$rows` does and finds the
/// corner's extrusion with `$extrude`.
macro_rules! vertex {
    ($rows:tt, $extrude:literal) => {
        concat!(
            ground_visibility!(),
            r#"

// Where a stroke starts in a circle without one: farther out than any
// fragment, so none is in it.
const STROKELESS: f32 = 1e4;

"#,
            feature_rows!($rows),
            row_constants!(),
            r#"

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    // The corner's extrusion.
    @location(0) extrude: vec2<f32>,
    // The values of the properties that vary by feature, the same at each
    // of the circle's corners: its color times its opacity, or only the
    // opacity where only it varies; likewise its stroke's; its blur,
    // negated, or the antialiasing's where that is more; and where its
    // stroke starts, as a fraction of its whole radius, or only the
    // stroke's width where only it varies.
#ifdef ROW_COLOR
    @location(1) @interpolate(flat) color: vec4<f32>,
#else
#ifdef ROW_OPACITY
    @location(1) @interpolate(flat) opacity: f32,
#endif
#endif
#ifdef ROW_STROKE_COLOR
    @location(2) @interpolate(flat) stroke_color: vec4<f32>,
#else
#ifdef ROW_STROKE_OPACITY
    @location(2) @interpolate(flat) stroke_opacity: f32,
#endif
#endif
#ifdef ROW_BLUR
    @location(3) @interpolate(flat) antialiased_blur: f32,
#else
    // A blur of about a pixel at least, which antialiases the circle's edge.
    @location(3) antialiasblur: f32,
#endif
#ifdef ROW_RADIUS
    @location(4) @interpolate(flat) stroke_start: f32,
#else
#ifdef ROW_STROKE_WIDTH
    @location(4) @interpolate(flat) stroke_width: f32,
#endif
#endif
#ifdef TERRAIN
    // How much of the circle the ground in front of its center leaves.
    @location(5) visibility: f32,
#endif
};

@vertex
fn main(in: VertexInput) -> VertexOutput {
    var out: VertexOutput;

    let drawable = drawableVector[globalIndex.value];
    let scale_with_map = props.scale_with_map != 0;
    let pitch_with_map = props.pitch_with_map != 0;

#ifdef ROW_INLINE
    let row = Row(0u, drawable.inline_row[0], drawable.inline_row[1]);
#else
#ifdef FEATURE_ROWS
    let row = load_row(in.feature, ROW_QUADS);
#else
    let row = 0u;
#endif
#endif
    let color = paint_color(props.color, row, ROW_COLOR, drawable.color_t);
    let radius = paint_float(props.radius, row, ROW_RADIUS, drawable.radius_t);
    let blur = paint_float(props.blur, row, ROW_BLUR, drawable.blur_t);
    let opacity = paint_float(props.opacity, row, ROW_OPACITY, drawable.opacity_t);
    let stroke_color = paint_color(props.stroke_color, row, ROW_STROKE_COLOR, drawable.stroke_color_t);
    let stroke_width = paint_float(props.stroke_width, row, ROW_STROKE_WIDTH, drawable.stroke_width_t);
    let stroke_opacity =
        paint_float(props.stroke_opacity, row, ROW_STROKE_OPACITY, drawable.stroke_opacity_t);

    let pos_f = vec2<f32>(f32(in.pos.x), f32(in.pos.y));
"#,
            $extrude,
            r#"
    let scaled_extrude = extrude * drawable.extrude_scale;
    let projection = projectionVector[globalIndex.value];
#ifdef ROW_TRANSLATE
    // The feature's own translation, in pixels, to tile units.
    let translate = paint_quad(vec4<f32>(0.0), row, ROW_TRANSLATE);
    let translate_matrix = mat2x2<f32>(projection.translate_matrix.xy, projection.translate_matrix.zw);
    let circle_center = floor(pos_f * 0.5) + translate_matrix * mix(translate.xy, translate.zw, drawable.translate_t);
#else
    let circle_center = floor(pos_f * 0.5);
#endif

    let radius_with_stroke = radius + stroke_width;

    // Over terrain, the circle stands on the ground under its center.
#ifdef TERRAIN
    let ele = in.ground_height;
    let view_height = paintParams.world_size.y / paintParams.pixel_ratio;
#ifdef PROJECTION_GLOBE
    out.visibility = ground_visibility(projectTileWithElevation(circle_center, ele, projection), view_height);
#else
    out.visibility = ground_visibility(drawable.matrix * vec4<f32>(circle_center, ele, 1.0), view_height);
#endif
#else
    let ele = 0.0;
#endif
    var position: vec4<f32>;
    if (pitch_with_map) {
#ifdef PROJECTION_GLOBE
        let center_vector = projectToSphere(circle_center + projection.translate, vec2<f32>(0.0, 0.0), projection);
        var angle_scale = drawable.globe_extrude_scale;
#endif
        var corner_position = circle_center;
        if (scale_with_map) {
            corner_position += scaled_extrude * radius_with_stroke;
#ifdef PROJECTION_GLOBE
            angle_scale *= radius_with_stroke;
#endif
        } else {
#ifdef PROJECTION_GLOBE
            let projected_center = interpolateProjection(circle_center, center_vector, ele, projection);
            angle_scale *= radius_with_stroke * (projected_center.w / paintParams.camera_to_center_distance);
#else
            let projected_center = drawable.matrix * vec4<f32>(circle_center, ele, 1.0);
#endif
            corner_position += scaled_extrude * radius_with_stroke *
                               (projected_center.w / paintParams.camera_to_center_distance);
        }
#ifdef PROJECTION_GLOBE
        let corner_vector = globeRotateVector(center_vector, extrude * angle_scale, projection);
        position = interpolateProjection(corner_position, corner_vector, ele, projection);
#else
        position = drawable.matrix * vec4<f32>(corner_position, ele, 1.0);
#endif
    } else {
#ifdef PROJECTION_GLOBE
        position = projectTileWithElevation(circle_center, ele, projection);
        if (position.z / position.w > 1.0) {
            position.x = 10000.0;
            position.y = 10000.0;
        }
#else
        position = drawable.matrix * vec4<f32>(circle_center, ele, 1.0);
#endif
        var factor = position.w;
        if (scale_with_map) {
            factor = paintParams.camera_to_center_distance;
        }
        let delta = scaled_extrude * radius_with_stroke * factor;
        position = vec4<f32>(position.x + delta.x, position.y + delta.y, position.z, position.w);
    }

    // A blur of about a pixel at least, which antialiases the circle's edge.
    let antialiasblur = 1.0 / max(paintParams.pixel_ratio * radius_with_stroke, 1e-6);

    out.position = select(
        position,
        applyLayerDepth(position, projection),
        pitch_with_map || (position.z >= 0.0 && position.z <= position.w),
    );
    out.extrude = extrude;
#ifdef ROW_COLOR
    out.color = color * opacity;
#else
#ifdef ROW_OPACITY
    out.opacity = opacity;
#endif
#endif
#ifdef ROW_STROKE_COLOR
    out.stroke_color = stroke_color * stroke_opacity;
#else
#ifdef ROW_STROKE_OPACITY
    out.stroke_opacity = stroke_opacity;
#endif
#endif
#ifdef ROW_BLUR
    out.antialiased_blur = -max(blur, antialiasblur);
#else
    out.antialiasblur = antialiasblur;
#endif
#ifdef ROW_RADIUS
    out.stroke_start = select(radius / radius_with_stroke, STROKELESS, stroke_width < 0.01);
#else
#ifdef ROW_STROKE_WIDTH
    out.stroke_width = stroke_width;
#endif
#endif

    return out;
}
"#
        )
    };
}

const FRAGMENT: &str = r"
const STROKELESS: f32 = 1e4;

struct FragmentInput {
    @location(0) extrude: vec2<f32>,
#ifdef ROW_COLOR
    @location(1) @interpolate(flat) color: vec4<f32>,
#else
#ifdef ROW_OPACITY
    @location(1) @interpolate(flat) opacity: f32,
#endif
#endif
#ifdef ROW_STROKE_COLOR
    @location(2) @interpolate(flat) stroke_color: vec4<f32>,
#else
#ifdef ROW_STROKE_OPACITY
    @location(2) @interpolate(flat) stroke_opacity: f32,
#endif
#endif
#ifdef ROW_BLUR
    @location(3) @interpolate(flat) antialiased_blur: f32,
#else
    @location(3) antialiasblur: f32,
#endif
#ifdef ROW_RADIUS
    @location(4) @interpolate(flat) stroke_start: f32,
#else
#ifdef ROW_STROKE_WIDTH
    @location(4) @interpolate(flat) stroke_width: f32,
#endif
#endif
#ifdef TERRAIN
    @location(5) visibility: f32,
#endif
};

@fragment
fn main(in: FragmentInput) -> @location(0) vec4<f32> {
#ifdef ROW_COLOR
    let color = in.color;
#else
#ifdef ROW_OPACITY
    let color = props.color * in.opacity;
#else
    let color = props.color * props.opacity;
#endif
#endif
#ifdef ROW_STROKE_COLOR
    let stroke_color = in.stroke_color;
#else
#ifdef ROW_STROKE_OPACITY
    let stroke_color = props.stroke_color * in.stroke_opacity;
#else
    let stroke_color = props.stroke_color * props.stroke_opacity;
#endif
#endif
#ifdef ROW_BLUR
    let antialiased_blur = in.antialiased_blur;
#else
    let antialiased_blur = -max(props.blur, in.antialiasblur);
#endif
#ifdef ROW_RADIUS
    let stroke_start = in.stroke_start;
#else
#ifdef ROW_STROKE_WIDTH
    let stroke_start =
        select(props.radius / (props.radius + in.stroke_width), STROKELESS, in.stroke_width < 0.01);
#else
    let stroke_start =
        select(props.radius / (props.radius + props.stroke_width), STROKELESS, props.stroke_width < 0.01);
#endif
#endif
    let extrude_length = length(in.extrude);
    let opacity_t = smoothstep(0.0, antialiased_blur, extrude_length - 1.0);
    let color_t = smoothstep(antialiased_blur, 0.0, extrude_length - stroke_start);

    let final_color = mix(color, stroke_color, color_t);
#ifdef TERRAIN
    return opacity_t * final_color * in.visibility;
#else
    return opacity_t * final_color;
#endif
}
";

pub(crate) const CIRCLE: WgslSource = WgslSource {
    vertex: Some(vertex!(
        texture,
        "    let extrude = glMod2v(pos_f, vec2<f32>(2.0, 2.0)) * 2.0 - vec2<f32>(1.0, 1.0);"
    )),
    fragment: Some(FRAGMENT),
    prelude: None,
};

pub(crate) const CIRCLE_ROW_BUFFER: WgslSource = WgslSource {
    vertex: Some(vertex!(buffer, "    let extrude = glMod2v(pos_f, vec2<f32>(2.0, 2.0)) * 2.0 - vec2<f32>(1.0, 1.0);")),
    fragment: Some(FRAGMENT),
    prelude: None,
};

pub(crate) const CIRCLE_GRID: WgslSource = WgslSource {
    vertex: Some(vertex!(texture, "    let extrude = in.extrude;")),
    fragment: Some(FRAGMENT),
    prelude: None,
};

pub(crate) const CIRCLE_GRID_ROW_BUFFER: WgslSource = WgslSource {
    vertex: Some(vertex!(buffer, "    let extrude = in.extrude;")),
    fragment: Some(FRAGMENT),
    prelude: None,
};
