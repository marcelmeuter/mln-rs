//! The MSL of the circles' programs.

use mln_engine::draw::ground::msl::ground_visibility;
use mln_engine::draw::rows::msl::feature_rows;
use mln_gfx::shaders::source::MslSource;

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

/// The program's source, which reads the rows as `$rows` does and finds the
/// corner's extrusion with `$extrude`.
macro_rules! source {
    ($rows:tt, $extrude:literal) => {
        MslSource {
            vertex_main_function: r"vertexMain",
            fragment_main_function: r"fragmentMain",
            source: concat!(
                ground_visibility!(),
                r#"

// Where a stroke starts in a circle without one: farther out than any
// fragment, so none is in it.
constant float STROKELESS = 1e4;

"#,
            feature_rows!($rows),
            row_constants!(),
            r#"

struct FragmentStage {
    float4 position [[position, invariant]];
    // The corner's extrusion.
    float2 extrude;
    // The values of the properties that vary by feature, the same at each
    // of the circle's corners: its color times its opacity, or only the
    // opacity where only it varies; likewise its stroke's; its blur,
    // negated, or the antialiasing's where that is more; and where its
    // stroke starts, as a fraction of its whole radius, or only the
    // stroke's width where only it varies.
#if defined(ROW_COLOR)
    half4 color [[flat]];
#elif defined(ROW_OPACITY)
    half opacity [[flat]];
#endif
#if defined(ROW_STROKE_COLOR)
    half4 stroke_color [[flat]];
#elif defined(ROW_STROKE_OPACITY)
    half stroke_opacity [[flat]];
#endif
#if defined(ROW_BLUR)
    float antialiased_blur [[flat]];
#else
    // A blur of about a pixel at least, which antialiases the circle's edge.
    float antialiasblur;
#endif
#if defined(ROW_RADIUS)
    float stroke_start [[flat]];
#elif defined(ROW_STROKE_WIDTH)
    half stroke_width [[flat]];
#endif
#if defined(TERRAIN)
    // How much of the circle the ground in front of its center leaves.
    float visibility;
#endif
};

FragmentStage vertex vertexMain(thread const VertexStage vertx [[stage_in]] MLN_VERTEX_BINDINGS) {

    device const CircleDrawableUBO& drawable = drawableVector[uboIndex];

#if defined(ROW_INLINE)
    const Row row = { 0, drawable.inline_row[0], drawable.inline_row[1] };
#elif defined(FEATURE_ROWS)
    const Row row = load_row(FEATURE_ROWS_ARG, vertx.feature, ROW_QUADS);
#else
    const uint row = 0;
#endif
    const float4 color          = paint_color(FEATURE_ROWS_ARG, props.color, row, COLOR_OFFSET, drawable.color_t);
    const float  radius         = paint_float(FEATURE_ROWS_ARG, props.radius, row, RADIUS_OFFSET, drawable.radius_t);
    const float  blur           = paint_float(FEATURE_ROWS_ARG, props.blur, row, BLUR_OFFSET, drawable.blur_t);
    const float  opacity        = paint_float(FEATURE_ROWS_ARG, props.opacity, row, OPACITY_OFFSET, drawable.opacity_t);
    const float4 stroke_color   = paint_color(FEATURE_ROWS_ARG, props.stroke_color, row, STROKE_COLOR_OFFSET, drawable.stroke_color_t);
    const float  stroke_width   = paint_float(FEATURE_ROWS_ARG, props.stroke_width, row, STROKE_WIDTH_OFFSET, drawable.stroke_width_t);
    const float  stroke_opacity = paint_float(FEATURE_ROWS_ARG, props.stroke_opacity, row, STROKE_OPACITY_OFFSET, drawable.stroke_opacity_t);

"#,
            $extrude,
            r#"
    const float2 scaled_extrude = extrude * drawable.extrude_scale;

    // multiply a_pos by 0.5, since we had it * 2 in order to sneak in extrusion data
    // Over terrain, the circle stands on the ground under its center.
    device const ProjectionUBO& projection = projectionVector[uboIndex];
#if defined(ROW_TRANSLATE)
    // The feature's own translation, in pixels, to tile units.
    const float4 translate = paint_quad(FEATURE_ROWS_ARG, float4(0.0), row, ROW_TRANSLATE);
    const float2x2 translate_matrix = float2x2(projection.translate_matrix.xy, projection.translate_matrix.zw);
    const float2 circle_center = floor(float2(vertx.pos) * 0.5) + translate_matrix * mix(translate.xy, translate.zw, drawable.translate_t);
#else
    const float2 circle_center = floor(float2(vertx.pos) * 0.5);
#endif
#if defined(TERRAIN)
    const float ele = vertx.ground_height;
    const float view_height = paintParams.world_size.y / paintParams.pixel_ratio;
#if defined(PROJECTION_GLOBE)
    const float visibility = ground_visibility(projectTileWithElevation(circle_center, ele, projection), view_height, ground_depth);
#else
    const float visibility = ground_visibility(drawable.matrix * float4(circle_center, ele, 1), view_height, ground_depth);
#endif
#else
    const float ele = 0.0;
#endif

    float4 position;
    if (props.pitch_with_map) {
#if defined(PROJECTION_GLOBE)
        const float3 center_vector = projectToSphere(circle_center + projectionVector[uboIndex].translate, float2(0.0, 0.0), projectionVector[uboIndex]);
        float angle_scale = drawable.globe_extrude_scale;
#endif
        float2 corner_position = circle_center;
        if (props.scale_with_map) {
            corner_position += scaled_extrude * (radius + stroke_width);
#if defined(PROJECTION_GLOBE)
            angle_scale *= (radius + stroke_width);
#endif
        } else {
            // Pitching the circle with the map effectively scales it with the map
            // To counteract the effect for pitch-scale: viewport, we rescale the
            // whole circle based on the pitch scaling effect at its central point
#if defined(PROJECTION_GLOBE)
            const float4 projected_center = interpolateProjection(circle_center, center_vector, ele, projectionVector[uboIndex]);
            angle_scale *= (radius + stroke_width) * (projected_center.w / paintParams.camera_to_center_distance);
#else
            const float4 projected_center = drawable.matrix * float4(circle_center, ele, 1);
#endif
            corner_position += scaled_extrude * (radius + stroke_width) *
                               (projected_center.w / paintParams.camera_to_center_distance);
        }

#if defined(PROJECTION_GLOBE)
        const float3 corner_vector = globeRotateVector(center_vector, extrude * angle_scale, projectionVector[uboIndex]);
        position = interpolateProjection(corner_position, corner_vector, ele, projectionVector[uboIndex]);
#else
        position = drawable.matrix * float4(corner_position, ele, 1);
#endif
    } else {
#if defined(PROJECTION_GLOBE)
        position = projectTileWithElevation(circle_center, ele, projectionVector[uboIndex]);
        if (position.z / position.w > 1.0) {
            position.xy = float2(10000.0);
        }
#else
        position = drawable.matrix * float4(circle_center, ele, 1);
#endif

        const float factor = props.scale_with_map ? paintParams.camera_to_center_distance : position.w;
        position.xy += scaled_extrude * (radius + stroke_width) * factor;
    }

    // This is a minimum blur distance that serves as a faux-antialiasing for
    // the circle. since blur is a ratio of the circle's size and the intent is
    // to keep the blur at roughly 1px, the two are inversely related.
    const half antialiasblur = 1.0 / paintParams.pixel_ratio / (radius + stroke_width);

    return {
        .position       = (props.pitch_with_map || (position.z >= 0.0 && position.z <= position.w))
                              ? applyLayerDepth(position, projectionVector[uboIndex])
                              : position,
        .extrude        = extrude,
#if defined(ROW_COLOR)
        .color          = half4(color * opacity),
#elif defined(ROW_OPACITY)
        .opacity        = half(opacity),
#endif
#if defined(ROW_STROKE_COLOR)
        .stroke_color   = half4(stroke_color * stroke_opacity),
#elif defined(ROW_STROKE_OPACITY)
        .stroke_opacity = half(stroke_opacity),
#endif
#if defined(ROW_BLUR)
        .antialiased_blur = -max(blur, float(antialiasblur)),
#else
        .antialiasblur  = antialiasblur,
#endif
#if defined(ROW_RADIUS)
        .stroke_start   = stroke_width < 0.01 ? STROKELESS : radius / (radius + stroke_width),
#elif defined(ROW_STROKE_WIDTH)
        .stroke_width   = half(stroke_width),
#endif
#if defined(TERRAIN)
        .visibility     = visibility,
#endif
    };
}

half4 fragment fragmentMain(FragmentStage in [[stage_in]] MLN_FRAGMENT_BINDINGS) {
#if defined(ROW_COLOR)
    const float4 color = float4(in.color);
#elif defined(ROW_OPACITY)
    const float4 color = float4(half4(props.color)) * float(in.opacity);
#else
    const float4 color = float4(half4(props.color)) * props.opacity;
#endif
#if defined(ROW_STROKE_COLOR)
    const float4 stroke_color = float4(in.stroke_color);
#elif defined(ROW_STROKE_OPACITY)
    const float4 stroke_color = float4(half4(props.stroke_color)) * float(in.stroke_opacity);
#else
    const float4 stroke_color = float4(half4(props.stroke_color)) * props.stroke_opacity;
#endif
#if defined(ROW_BLUR)
    const float antialiased_blur = in.antialiased_blur;
#else
    const float antialiased_blur = -max(props.blur, in.antialiasblur);
#endif
#if defined(ROW_RADIUS)
    const float stroke_start = in.stroke_start;
#elif defined(ROW_STROKE_WIDTH)
    const float stroke_width = in.stroke_width;
    const float stroke_start = stroke_width < 0.01 ? STROKELESS : props.radius / (props.radius + stroke_width);
#else
    const float stroke_start = props.stroke_width < 0.01 ? STROKELESS : props.radius / (props.radius + props.stroke_width);
#endif
    const float extrude_length = length(in.extrude);
    const float opacity_t = smoothstep(0.0, antialiased_blur, extrude_length - 1.0);
    const float color_t = smoothstep(antialiased_blur, 0.0, extrude_length - stroke_start);

#if defined(TERRAIN)
    return half4(opacity_t * mix(color, stroke_color, color_t) * in.visibility);
#else
    return half4(opacity_t * mix(color, stroke_color, color_t));
#endif
}
"#
            ),
            fast_math: true,
        }
    };
}

pub(crate) const CIRCLE: MslSource =
    source!(texture, "    const float2 extrude = glMod(float2(vertx.pos), 2.0) * 2.0 - 1.0;");

pub(crate) const CIRCLE_ROW_BUFFER: MslSource =
    source!(buffer, "    const float2 extrude = glMod(float2(vertx.pos), 2.0) * 2.0 - 1.0;");

pub(crate) const CIRCLE_GRID: MslSource = source!(texture, "    const float2 extrude = vertx.extrude;");

pub(crate) const CIRCLE_GRID_ROW_BUFFER: MslSource = source!(buffer, "    const float2 extrude = vertx.extrude;");
