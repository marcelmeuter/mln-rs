//! The GLSL (for Vulkan, D3D12, OpenGL, and OpenGL ES) of the circles'
//! programs.

use mln_engine::draw::ground::glsl::ground_visibility;
use mln_engine::draw::rows::glsl::feature_rows;
use mln_gfx::shaders::block::UniformBlock;
use mln_gfx::shaders::source::Precision::{Low, Medium};
use mln_gfx::shaders::source::{GlslEsDeclarations, GlslEsSource, GlslSource};

use super::ubo::{CircleDrawableUBO, CircleEvaluatedPropsUBO};

/// The precisions of the circles' values.
const CIRCLE_DECLARATIONS: GlslEsDeclarations = GlslEsDeclarations {
    members: &[
        (
            CircleDrawableUBO::BLOCK,
            Low,
            &["color_t", "radius_t", "blur_t", "opacity_t", "stroke_color_t", "stroke_width_t", "stroke_opacity_t"],
        ),
        (CircleEvaluatedPropsUBO::BLOCK, Medium, &["radius", "stroke_width"]),
        (CircleEvaluatedPropsUBO::BLOCK, Low, &["blur", "opacity", "stroke_opacity"]),
    ],
    attributes: &[],
    highp_samplers: &["ground_depth", "feature_rows"],
};

/// The row's layout, which a draw bakes into its pipeline: how many quads a
/// row has, and where each property's values are in it, the key's
/// `ROW_<NAME>`, as `<NAME>_OFFSET`, or `NOT_IN_ROW` where the property takes
/// the layer's value. The draw's key sets the `ROW_<NAME>` of its layout
/// (`layer::circle_rows`), which the stages test for whether the
/// property varies by feature.
macro_rules! row_constants {
    () => {
        r"
#ifndef ROW_QUADS
#define ROW_QUADS 1u
#endif
#ifdef ROW_COLOR
#define COLOR_OFFSET ROW_COLOR
#else
#define COLOR_OFFSET 0xffffffffu
#endif
#ifdef ROW_RADIUS
#define RADIUS_OFFSET ROW_RADIUS
#else
#define RADIUS_OFFSET 0xffffffffu
#endif
#ifdef ROW_BLUR
#define BLUR_OFFSET ROW_BLUR
#else
#define BLUR_OFFSET 0xffffffffu
#endif
#ifdef ROW_OPACITY
#define OPACITY_OFFSET ROW_OPACITY
#else
#define OPACITY_OFFSET 0xffffffffu
#endif
#ifdef ROW_STROKE_COLOR
#define STROKE_COLOR_OFFSET ROW_STROKE_COLOR
#else
#define STROKE_COLOR_OFFSET 0xffffffffu
#endif
#ifdef ROW_STROKE_WIDTH
#define STROKE_WIDTH_OFFSET ROW_STROKE_WIDTH
#else
#define STROKE_WIDTH_OFFSET 0xffffffffu
#endif
#ifdef ROW_STROKE_OPACITY
#define STROKE_OPACITY_OFFSET ROW_STROKE_OPACITY
#else
#define STROKE_OPACITY_OFFSET 0xffffffffu
#endif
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
#define STROKELESS 1e4

"#,
            feature_rows!($rows),
            row_constants!(),
            r#"

// The corner's extrusion.
MLN_LOC(0) out mediump vec2 v_extrude;
// The values of the properties that vary by feature, the same at each of
// the circle's corners: its color times its opacity, or only the opacity
// where only it varies; likewise its stroke's; its blur, negated, or the
// antialiasing's where that is more; and where its stroke starts, as a
// fraction of its whole radius, or only the stroke's width where only it
// varies.
#if defined(ROW_COLOR)
MLN_LOC(1) flat out highp vec4 v_color;
#elif defined(ROW_OPACITY)
MLN_LOC(1) flat out lowp float v_opacity;
#endif
#if defined(ROW_STROKE_COLOR)
MLN_LOC(2) flat out highp vec4 v_stroke_color;
#elif defined(ROW_STROKE_OPACITY)
MLN_LOC(2) flat out lowp float v_stroke_opacity;
#endif
#ifdef ROW_BLUR
MLN_LOC(3) flat out lowp float v_antialiased_blur;
#else
// A blur of about a pixel at least, which antialiases the circle's edge.
MLN_LOC(3) out lowp float v_antialiasblur;
#endif
#if defined(ROW_RADIUS)
MLN_LOC(4) flat out mediump float v_stroke_start;
#elif defined(ROW_STROKE_WIDTH)
MLN_LOC(4) flat out mediump float v_stroke_width;
#endif

#ifdef TERRAIN
// How much of the circle the ground in front of its center leaves.
MLN_LOC(5) out highp float v_visibility;
#endif

void main() {
#if defined(ROW_INLINE)
    Row row = Row(0u, MLN_ELEM(drawableVector).inline_row[0], MLN_ELEM(drawableVector).inline_row[1]);
#elif defined(FEATURE_ROWS)
    Row row = load_row(a_feature, ROW_QUADS);
#else
    highp uint row = 0u;
#endif
    highp vec4 color = paint_color(props.color, row, COLOR_OFFSET,
                                   MLN_ELEM(drawableVector).color_t);
    mediump float radius = paint_float(props.radius, row, RADIUS_OFFSET,
                                       MLN_ELEM(drawableVector).radius_t);
    lowp float blur = paint_float(props.blur, row, BLUR_OFFSET,
                                  MLN_ELEM(drawableVector).blur_t);
    lowp float opacity = paint_float(props.opacity, row, OPACITY_OFFSET,
                                     MLN_ELEM(drawableVector).opacity_t);
    highp vec4 stroke_color = paint_color(props.stroke_color, row, STROKE_COLOR_OFFSET,
                                          MLN_ELEM(drawableVector).stroke_color_t);
    mediump float stroke_width = paint_float(props.stroke_width, row, STROKE_WIDTH_OFFSET,
                                             MLN_ELEM(drawableVector).stroke_width_t);
    lowp float stroke_opacity = paint_float(props.stroke_opacity, row,
                                            STROKE_OPACITY_OFFSET,
                                            MLN_ELEM(drawableVector).stroke_opacity_t);

    vec2 pos = vec2(a_pos);
"#,
            $extrude,
            r#"
    vec2 scaled_extrude = extrude * MLN_ELEM(drawableVector).extrude_scale;

    // multiply a_pos by 0.5, since we had it * 2 in order to sneak in extrusion data
    vec2 circle_center = floor(pos * 0.5);
#ifdef ROW_TRANSLATE
    // The feature's own translation, in pixels, to tile units.
    highp vec4 translate = paint_quad(vec4(0.0), row, ROW_TRANSLATE);
    highp vec4 translate_matrix = MLN_PROJECTION.translate_matrix;
    circle_center += mat2(translate_matrix.xy, translate_matrix.zw) *
                     mix(translate.xy, translate.zw, MLN_ELEM(drawableVector).translate_t);
#endif
    // Over terrain, the circle stands on the ground under its center.
#ifdef TERRAIN
    highp float ele = a_ground_height;
    highp float view_height = paintParams.world_size.y / paintParams.pixel_ratio;
#ifdef PROJECTION_GLOBE
    v_visibility = ground_visibility(projectTileWithElevation(circle_center, ele), view_height);
#else
    v_visibility = ground_visibility(MLN_ELEM(drawableVector).matrix * vec4(circle_center, ele, 1.0), view_height);
#endif
#else
    highp float ele = 0.0;
#endif
    if (props.pitch_with_map != 0) {
#ifdef PROJECTION_GLOBE
        vec3 center_vector = projectToSphere(circle_center + MLN_PROJECTION.translate, vec2(0.0, 0.0));
        float angle_scale = MLN_ELEM(drawableVector).globe_extrude_scale;
#endif
        vec2 corner_position = circle_center;
        if (props.scale_with_map != 0) {
            corner_position += scaled_extrude * (radius + stroke_width);
#ifdef PROJECTION_GLOBE
            angle_scale *= (radius + stroke_width);
#endif
        } else {
            // Pitching the circle with the map effectively scales it with the map
            // To counteract the effect for pitch-scale: viewport, we rescale the
            // whole circle based on the pitch scaling effect at its central point
#ifdef PROJECTION_GLOBE
            vec4 projected_center = interpolateProjection(circle_center, center_vector, ele);
            angle_scale *= (radius + stroke_width) * (projected_center.w / paintParams.camera_to_center_distance);
#else
            vec4 projected_center = MLN_ELEM(drawableVector).matrix * vec4(circle_center, ele, 1.0);
#endif
            corner_position += scaled_extrude * (radius + stroke_width) *
                               (projected_center.w / paintParams.camera_to_center_distance);
        }

#ifdef PROJECTION_GLOBE
        vec3 corner_vector = globeRotateVector(center_vector, extrude * angle_scale);
        gl_Position = interpolateProjection(corner_position, corner_vector, ele);
#else
        gl_Position = MLN_ELEM(drawableVector).matrix * vec4(corner_position, ele, 1.0);
#endif
    } else {
#ifdef PROJECTION_GLOBE
        gl_Position = projectTileWithElevation(circle_center, ele);
        if (gl_Position.z / gl_Position.w > 1.0) {
            gl_Position.xy = vec2(10000.0);
        }
#else
        gl_Position = MLN_ELEM(drawableVector).matrix * vec4(circle_center, ele, 1.0);
#endif

        float factor = props.scale_with_map != 0 ? paintParams.camera_to_center_distance : gl_Position.w;
        gl_Position.xy += scaled_extrude * (radius + stroke_width) * factor;
    }
#ifdef MLN_GL
    if (props.pitch_with_map != 0 || (gl_Position.z >= -gl_Position.w && gl_Position.z <= gl_Position.w)) {
        gl_Position = applyLayerDepth(gl_Position);
    }
#else
    if (props.pitch_with_map != 0 || (gl_Position.z >= 0.0 && gl_Position.z <= gl_Position.w)) {
        gl_Position = applyLayerDepth(gl_Position);
    }
#endif

    // This is a minimum blur distance that serves as a faux-antialiasing for
    // the circle. since blur is a ratio of the circle's size and the intent is
    // to keep the blur at roughly 1px, the two are inversely related.
    lowp float antialiasblur = 1.0 / paintParams.pixel_ratio / (radius + stroke_width);

    v_extrude = extrude;
#if defined(ROW_COLOR)
    v_color = color * opacity;
#elif defined(ROW_OPACITY)
    v_opacity = opacity;
#endif
#if defined(ROW_STROKE_COLOR)
    v_stroke_color = stroke_color * stroke_opacity;
#elif defined(ROW_STROKE_OPACITY)
    v_stroke_opacity = stroke_opacity;
#endif
#ifdef ROW_BLUR
    v_antialiased_blur = -max(blur, antialiasblur);
#else
    v_antialiasblur = antialiasblur;
#endif
#if defined(ROW_RADIUS)
    v_stroke_start = stroke_width < 0.01 ? STROKELESS : radius / (radius + stroke_width);
#elif defined(ROW_STROKE_WIDTH)
    v_stroke_width = stroke_width;
#endif
}
"#
        )
    };
}

const FRAGMENT: &str = r"
#define STROKELESS 1e4

MLN_LOC(0) in mediump vec2 v_extrude;
#if defined(ROW_COLOR)
MLN_LOC(1) flat in highp vec4 v_color;
#elif defined(ROW_OPACITY)
MLN_LOC(1) flat in lowp float v_opacity;
#endif
#if defined(ROW_STROKE_COLOR)
MLN_LOC(2) flat in highp vec4 v_stroke_color;
#elif defined(ROW_STROKE_OPACITY)
MLN_LOC(2) flat in lowp float v_stroke_opacity;
#endif
#ifdef ROW_BLUR
MLN_LOC(3) flat in lowp float v_antialiased_blur;
#else
MLN_LOC(3) in lowp float v_antialiasblur;
#endif
#if defined(ROW_RADIUS)
MLN_LOC(4) flat in mediump float v_stroke_start;
#elif defined(ROW_STROKE_WIDTH)
MLN_LOC(4) flat in mediump float v_stroke_width;
#endif

#ifdef TERRAIN
MLN_LOC(5) in highp float v_visibility;
#endif

void main() {
#if defined(ROW_COLOR)
    highp vec4 color = v_color;
#elif defined(ROW_OPACITY)
    highp vec4 color = props.color * v_opacity;
#else
    highp vec4 color = props.color * props.opacity;
#endif
#if defined(ROW_STROKE_COLOR)
    highp vec4 stroke_color = v_stroke_color;
#elif defined(ROW_STROKE_OPACITY)
    highp vec4 stroke_color = props.stroke_color * v_stroke_opacity;
#else
    highp vec4 stroke_color = props.stroke_color * props.stroke_opacity;
#endif
#ifdef ROW_BLUR
    lowp float antialiased_blur = v_antialiased_blur;
#else
    lowp float antialiased_blur = -max(props.blur, v_antialiasblur);
#endif
#if defined(ROW_RADIUS)
    mediump float stroke_start = v_stroke_start;
#elif defined(ROW_STROKE_WIDTH)
    mediump float stroke_start =
        v_stroke_width < 0.01 ? STROKELESS : props.radius / (props.radius + v_stroke_width);
#else
    mediump float stroke_start =
        props.stroke_width < 0.01 ? STROKELESS : props.radius / (props.radius + props.stroke_width);
#endif
    float extrude_length = length(v_extrude);
    float opacity_t = smoothstep(0.0, antialiased_blur, extrude_length - 1.0);
    float color_t = smoothstep(antialiased_blur, 0.0, extrude_length - stroke_start);

    fragColor = opacity_t * mix(color, stroke_color, color_t);
#ifdef TERRAIN
    fragColor *= v_visibility;
#endif
}
";

pub(crate) const CIRCLE: GlslSource =
    GlslSource { vertex: vertex!(texture, "    vec2 extrude = mod(pos, 2.0) * 2.0 - 1.0;"), fragment: FRAGMENT };

pub(crate) const CIRCLE_ES: GlslEsSource = CIRCLE.es(&CIRCLE_DECLARATIONS);

pub(crate) const CIRCLE_ROW_BUFFER: GlslSource =
    GlslSource { vertex: vertex!(buffer, "    vec2 extrude = mod(pos, 2.0) * 2.0 - 1.0;"), fragment: FRAGMENT };

pub(crate) const CIRCLE_GRID: GlslSource =
    GlslSource { vertex: vertex!(texture, "    vec2 extrude = a_extrude;"), fragment: FRAGMENT };

pub(crate) const CIRCLE_GRID_ES: GlslEsSource = CIRCLE_GRID.es(&CIRCLE_DECLARATIONS);

pub(crate) const CIRCLE_GRID_ROW_BUFFER: GlslSource =
    GlslSource { vertex: vertex!(buffer, "    vec2 extrude = a_extrude;"), fragment: FRAGMENT };
