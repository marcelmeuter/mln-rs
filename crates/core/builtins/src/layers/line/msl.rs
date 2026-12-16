//! The MSL of the lines' programs.

use mln_engine::draw::rows::msl::feature_rows;
use mln_gfx::shaders::source::MslSource;

/// The line programs' `LINE_NORMAL_SCALE`.
macro_rules! line_constants {
    () => {
        r#"
// The maximum allowed miter limit is 2.0 at the moment. the extrude normal is stored
// in a byte (-128..127). We scale regular normals up to length 63, but there are also
// "special" normals that have a bigger length (of up to 126 in this case).
#define LINE_NORMAL_SCALE (1.0 / (127 / 2))

"#
    };
}

/// The row's layout, which a draw bakes into its pipeline: how many quads a
/// row has, and where each property's values are in it, as the paint
/// functions take them (`<NAME>_IN_ROW`): the key's `ROW_<NAME>`, which a
/// draw's key has only for the properties of its layout
/// (`layer::line_rows`), or `NOT_IN_ROW`, where the property takes the
/// layer's value. The stages test `ROW_<NAME>` to tell whether the property
/// varies by feature in the draw.
macro_rules! row_constants {
    () => {
        r"
#ifndef ROW_QUADS
#define ROW_QUADS 1u
#endif
#if defined(ROW_COLOR)
#define COLOR_IN_ROW ROW_COLOR
#else
#define COLOR_IN_ROW 0xffffffffu
#endif
#if defined(ROW_BLUR)
#define BLUR_IN_ROW ROW_BLUR
#else
#define BLUR_IN_ROW 0xffffffffu
#endif
#if defined(ROW_OPACITY)
#define OPACITY_IN_ROW ROW_OPACITY
#else
#define OPACITY_IN_ROW 0xffffffffu
#endif
#if defined(ROW_GAPWIDTH)
#define GAPWIDTH_IN_ROW ROW_GAPWIDTH
#else
#define GAPWIDTH_IN_ROW 0xffffffffu
#endif
#if defined(ROW_OFFSET)
#define OFFSET_IN_ROW ROW_OFFSET
#else
#define OFFSET_IN_ROW 0xffffffffu
#endif
#if defined(ROW_WIDTH)
#define WIDTH_IN_ROW ROW_WIDTH
#else
#define WIDTH_IN_ROW 0xffffffffu
#endif
#if defined(ROW_FLOORWIDTH)
#define FLOORWIDTH_IN_ROW ROW_FLOORWIDTH
#else
#define FLOORWIDTH_IN_ROW 0xffffffffu
#endif
#if defined(ROW_PATTERN)
#define PATTERN_IN_ROW ROW_PATTERN
#else
#define PATTERN_IN_ROW 0xffffffffu
#endif
"
    };
}

/// The row of the vertex's feature, `row`, in a variant that reads rows,
/// and 0, which the paint functions ignore, in one that doesn't. A table's
/// row number is in the high half of `vertx.feature`, which also holds the
/// vertex's offset direction, unless the vertex has a stream of its own for
/// it (`FEATURE_STREAM`).
/// `feature_row!(inline)`, in a program whose block has an inline row,
/// reads that row instead in a variant that has one (`ROW_INLINE`).
macro_rules! feature_row {
    () => {
        r"
#if defined(FEATURE_STREAM)
    const Row row = load_row(FEATURE_ROWS_ARG, vertx.feature, ROW_QUADS);
#elif defined(FEATURE_ROWS)
    const Row row = load_row(FEATURE_ROWS_ARG, vertx.feature >> 16, ROW_QUADS);
#else
    const uint row = 0;
#endif
"
    };
    (inline) => {
        concat!(
            r"
#if defined(ROW_INLINE)
    const Row row = { 0, drawable.inline_row[0], drawable.inline_row[1] };
#else
",
            feature_row!(),
            "#endif\n"
        )
    };
}

/// `pos`, the vertex's position `tile_pos` moved by its feature's own
/// translation, in tile units, where the draw reads it from the row
/// (`ROW_TRANSLATE`), along the axes of the layer's `line-translate-anchor`
/// (the projection's `translate_matrix`).
macro_rules! translated_pos {
    () => {
        r"
#if defined(ROW_TRANSLATE)
    // The feature's own translation, in pixels, to tile units.
    const float4 translate = paint_quad(FEATURE_ROWS_ARG, float4(0.0), row, ROW_TRANSLATE);
    const float4 translate_matrix = projectionVector[uboIndex].translate_matrix;
    const float2 pos = tile_pos + float2x2(translate_matrix.xy, translate_matrix.zw) *
                                  mix(translate.xy, translate.zw, drawable.translate_t);
#else
    const float2 pos = tile_pos;
#endif
"
    };
}

/// Ends the vertex stage of a line that draws nothing, in a variant whose
/// values vary by feature: one that is transparent, or has no width, which
/// puts each of its vertices on the line itself (`outset` 0). Its vertices
/// go to one point outside the clip volume.
macro_rules! cull {
    () => {
        r"
#if defined(PER_FEATURE)
    if (opacity <= 0.0 || outset == 0.0) {
        return { .position = float4(2.0, 2.0, 2.0, 1.0) };
    }
#endif
"
    };
}

/// A dashed vertex stage's patterns: where the dash array differs by
/// feature (`ROW_DASHARRAY`), the feature's pattern in the bucket's dash
/// atlas, its middle row, row span and length (`dash_width`), from its row;
/// otherwise the draw's.
macro_rules! dash_patterns {
    () => {
        r"
    float2 patternscale_a = drawable.patternscale_a;
    float2 patternscale_b = drawable.patternscale_b;
    float tex_y_a = drawable.tex_y_a;
    float tex_y_b = drawable.tex_y_b;
#if defined(ROW_DASHARRAY)
    const float4 dash = row_quad(FEATURE_ROWS_ARG, row, ROW_DASHARRAY);
    patternscale_a = float2(drawable.patternscale_a.x / dash.z, -dash.y / 2.0 / drawable.atlas_height);
    patternscale_b = float2(drawable.patternscale_b.x / dash.z, patternscale_a.y);
    tex_y_a = (dash.x + 0.5) / drawable.atlas_height;
    tex_y_b = tex_y_a;
    const float dash_width = dash.z;
#endif
"
    };
}

/// The dashed gradient lines' program, which reads the rows as `$rows`
/// does.
macro_rules! gradient_sdf {
    ($rows:tt) => {
        MslSource {
            vertex_main_function: r"vertexMain",
            fragment_main_function: r"fragmentMain",
            source: concat!(
                line_constants!(),
                feature_rows!($rows),
                row_constants!(),
                r"

struct FragmentStage {
    float4 position [[position, invariant]];
#if defined(PROJECTION_GLOBE)
    float tile_x;
#endif
    float2 width2;
    float2 normal;
    float2 tex_a;
    float2 tex_b;
    half gamma_scale;
    float2 uv;
    // The line's values that vary by feature in the draw, and its dash
    // length where its dash array does: the same at each of its vertices.
#if defined(ROW_BLUR)
    float blur [[flat]];
#endif
#if defined(ROW_OPACITY)
    float opacity [[flat]];
#endif
#if defined(ROW_FLOORWIDTH)
    float floorwidth [[flat]];
#endif
#if defined(ROW_DASHARRAY)
    float dash_width [[flat]];
#endif
};

FragmentStage vertex vertexMain(thread const VertexStage vertx [[stage_in]] MLN_VERTEX_BINDINGS) {

    device const LineSDFDrawableUBO& drawable = drawableVector[uboIndex];
",
                feature_row!(),
                r"
    const auto gapwidth = paint_float(FEATURE_ROWS_ARG, props.gapwidth, row, GAPWIDTH_IN_ROW, drawable.gapwidth_t) / 2.0;
    const auto offset   = paint_float(FEATURE_ROWS_ARG, props.offset, row, OFFSET_IN_ROW, drawable.offset_t) * -1.0;
    const auto width    = paint_float(FEATURE_ROWS_ARG, props.width, row, WIDTH_IN_ROW, drawable.width_t);
    const float opacity = paint_float(FEATURE_ROWS_ARG, props.opacity, row, OPACITY_IN_ROW, drawable.opacity_t);
    const auto floorwidth = paint_float(FEATURE_ROWS_ARG, props.floorwidth, row, FLOORWIDTH_IN_ROW, drawable.floorwidth_t);

    // the distance over which the line edge fades out.
    // Retina devices need a smaller distance to avoid aliasing.
    const float ANTIALIASING = 1.0 / paintParams.pixel_ratio / 2.0;
    const float LINE_DISTANCE_SCALE = 2.0;

    const float2 a_extrude = float2(vertx.data.xy) - 128.0;
    const float linesofar = (floor(float(vertx.data.z) / 4.0) + float(vertx.data.w) * 64.0) * LINE_DISTANCE_SCALE;
    // Along the row of the tile's color ramp that covers the clipped line.
    const float2 v_uv = float2(vertx.progress.x, (vertx.progress.y + 0.5) / drawable.ramp_height);
    const float2 tile_pos = floor(float2(vertx.pos_normal) * 0.5);

    // x is 1 if it's a round cap, 0 otherwise
    // y is 1 if the normal points up, and -1 if it points down
    // We store these in the least significant bit of a_pos_normal
    const float2 normal = float2(vertx.pos_normal) - 2.0 * tile_pos;
    const float2 v_normal = float2(normal.x, normal.y * 2.0 - 1.0);
",
                translated_pos!(),
                r"
    const float halfwidth = width / 2.0;
    const float inset = gapwidth + (gapwidth > 0.0 ? ANTIALIASING : 0.0);
    const float outset = gapwidth + halfwidth * (gapwidth > 0.0 ? 2.0 : 1.0) + (halfwidth == 0.0 ? 0.0 : ANTIALIASING);
",
                cull!(),
                r"

    // Scale the extrusion vector down to a normal and then up by the line width of this vertex.
    const float2 dist = outset * a_extrude * LINE_NORMAL_SCALE;

    // Offset the line to the side: along the miter vector of a join, which
    // every vertex of the join shares, and the vertex's normal elsewhere.
    const float2 offset2 = offset * float2(vertx.offset_normal) * LINE_NORMAL_SCALE * v_normal.y;

#if defined(PROJECTION_GLOBE)
    const float adjustedThickness = projectLineThickness(pos.y, projectionVector[uboIndex]);
    const float4 projected_no_extrude = projectTile(pos + offset2 / drawable.ratio * adjustedThickness, projectionVector[uboIndex]);
    const float2 extrudedPos = pos + (offset2 + dist) / drawable.ratio * adjustedThickness;
    const float4 position = projectTile(extrudedPos, projectionVector[uboIndex]);
    const float4 projected_extrude = position - projected_no_extrude;
#else
    const float4 projected_extrude = drawable.matrix * float4(dist / drawable.ratio, 0.0, 0.0);
    const float4 position = applyLayerDepth(drawable.matrix * float4(pos + offset2 / drawable.ratio, 0.0, 1.0) + projected_extrude, projectionVector[uboIndex]);
#endif

    // calculate how much the perspective view squishes or stretches the extrude
    const float extrude_length_without_perspective = length(dist);
    const float extrude_length_with_perspective = length(projected_extrude.xy / position.w * paintParams.units_to_pixels);
",
                dash_patterns!(),
                r"
    return {
        .position     = position,
#if defined(PROJECTION_GLOBE)
        .tile_x       = antimeridianClipX(extrudedPos, projectionVector[uboIndex]),
#endif
        .width2       = float2(outset, inset),
        .normal       = v_normal,
        .tex_a        = float2(linesofar * patternscale_a.x / floorwidth, v_normal.y * patternscale_a.y + tex_y_a),
        .tex_b        = float2(linesofar * patternscale_b.x / floorwidth, v_normal.y * patternscale_b.y + tex_y_b),
        .gamma_scale  = half(extrude_length_without_perspective / extrude_length_with_perspective),
        .uv           = v_uv,
#if defined(ROW_BLUR)
        .blur         = paint_float(FEATURE_ROWS_ARG, props.blur, row, BLUR_IN_ROW, drawable.blur_t),
#endif
#if defined(ROW_OPACITY)
        .opacity      = opacity,
#endif
#if defined(ROW_FLOORWIDTH)
        .floorwidth   = floorwidth,
#endif
#if defined(ROW_DASHARRAY)
        .dash_width   = dash_width,
#endif
    };
}

half4 fragment fragmentMain(FragmentStage in [[stage_in]] MLN_FRAGMENT_BINDINGS) {
#if defined(PROJECTION_GLOBE)
    if (clippedAtAntimeridian(in.tile_x)) {
        discard_fragment();
    }
#endif

    device const LineSDFTilePropsUBO& tileProps = tilePropsVector[uboIndex];

#if defined(ROW_BLUR)
    const float blur = in.blur;
#else
    const float blur = props.blur;
#endif
#if defined(ROW_OPACITY)
    const float opacity = in.opacity;
#else
    const float opacity = props.opacity;
#endif
#if defined(ROW_FLOORWIDTH)
    const float floorwidth = in.floorwidth;
#else
    const auto floorwidth = props.floorwidth;
#endif
#if defined(ROW_DASHARRAY)
    const float sdfgamma = tileProps.sdfgamma / in.dash_width;
#else
    const float sdfgamma = tileProps.sdfgamma;
#endif

    // Calculate the distance of the pixel from the line in pixels.
    const float dist = length(in.normal) * in.width2.x;

    // Calculate the antialiasing fade factor. This is either when fading in the
    // line in case of an offset line (`v_width2.y`) or when fading out (`v_width2.x`)
    const float blur2 = (blur + 1.0 / paintParams.pixel_ratio) * in.gamma_scale;

    const float sdfdist_a = image_dash.sample(image_dash_sampler, in.tex_a).a;
    const float sdfdist_b = image_dash.sample(image_dash_sampler, in.tex_b).a;
    const float sdfdist = mix(sdfdist_a, sdfdist_b, tileProps.mix);
    const float alpha = clamp(min(dist - (in.width2.y - blur2), in.width2.x - dist) / blur2, 0.0, 1.0) *
                        smoothstep(0.5 - sdfgamma / floorwidth, 0.5 + sdfgamma / floorwidth, sdfdist);

    const float4 color = image.sample(image_sampler, in.uv);

    return half4(color * (alpha * opacity));
}
",
            ),
            fast_math: true,
        }
    };
}

pub(crate) const LINE_GRADIENT_SDF: MslSource = gradient_sdf!(texture);

pub(crate) const LINE_GRADIENT_SDF_ROW_BUFFER: MslSource = gradient_sdf!(buffer);

/// The gradient lines' program, which reads the rows as `$rows` does.
macro_rules! gradient {
    ($rows:tt) => {
        MslSource {
            vertex_main_function: r"vertexMain",
            fragment_main_function: r"fragmentMain",
            source: concat!(
                line_constants!(),
                feature_rows!($rows),
                row_constants!(),
                r"

struct FragmentStage {
    float4 position [[position, invariant]];
#if defined(PROJECTION_GLOBE)
    float tile_x;
#endif
    float2 width2;
    half2 normal;
    half gamma_scale;
    float2 uv;
    // The line's values that vary by feature in the draw: the same at each
    // of its vertices.
#if defined(ROW_BLUR)
    half blur [[flat]];
#endif
#if defined(ROW_OPACITY)
    half opacity [[flat]];
#endif
};

FragmentStage vertex vertexMain(thread const VertexStage vertx [[stage_in]] MLN_VERTEX_BINDINGS) {

    device const LineGradientDrawableUBO& drawable = drawableVector[uboIndex];
",
                feature_row!(inline),
                r"
    const auto gapwidth = paint_float(FEATURE_ROWS_ARG, props.gapwidth, row, GAPWIDTH_IN_ROW, drawable.gapwidth_t) / 2;
    const auto offset   = paint_float(FEATURE_ROWS_ARG, props.offset, row, OFFSET_IN_ROW, drawable.offset_t) * -1;
    const auto width    = paint_float(FEATURE_ROWS_ARG, props.width, row, WIDTH_IN_ROW, drawable.width_t);
    const float opacity = paint_float(FEATURE_ROWS_ARG, props.opacity, row, OPACITY_IN_ROW, drawable.opacity_t);

    // the distance over which the line edge fades out.
    // Retina devices need a smaller distance to avoid aliasing.
    const float ANTIALIASING = 1.0 / paintParams.pixel_ratio / 2.0;

    const float2 a_extrude = float2(vertx.data.xy) - 128.0;
    // Along the row of the tile's color ramp that covers the clipped line.
    const float2 v_uv = float2(vertx.progress.x, (vertx.progress.y + 0.5) / drawable.ramp_height);
    const float2 tile_pos = floor(float2(vertx.pos_normal) * 0.5);

    // x is 1 if it's a round cap, 0 otherwise
    // y is 1 if the normal points up, and -1 if it points down
    // We store these in the least significant bit of a_pos_normal
    const float2 normal = float2(vertx.pos_normal) - 2.0 * tile_pos;
    const float2 v_normal = float2(normal.x, normal.y * 2.0 - 1.0);
",
                translated_pos!(),
                r"
    const float halfwidth = width / 2.0;
    const float inset = gapwidth + (gapwidth > 0.0 ? ANTIALIASING : 0.0);
    const float outset = gapwidth + halfwidth * (gapwidth > 0.0 ? 2.0 : 1.0) + (halfwidth == 0.0 ? 0.0 : ANTIALIASING);
",
                cull!(),
                r"

    // Scale the extrusion vector down to a normal and then up by the line width of this vertex.
    const float2 dist = outset * a_extrude * LINE_NORMAL_SCALE;

    // Offset the line to the side: along the miter vector of a join, which
    // every vertex of the join shares, and the vertex's normal elsewhere.
    const float2 offset2 = offset * float2(vertx.offset_normal) * LINE_NORMAL_SCALE * v_normal.y;

#if defined(PROJECTION_GLOBE)
    const float adjustedThickness = projectLineThickness(pos.y, projectionVector[uboIndex]);
    const float4 projected_no_extrude = projectTile(pos + offset2 / drawable.ratio * adjustedThickness, projectionVector[uboIndex]);
    const float2 extrudedPos = pos + (offset2 + dist) / drawable.ratio * adjustedThickness;
    const float4 position = projectTile(extrudedPos, projectionVector[uboIndex]);
    const float4 projected_extrude = position - projected_no_extrude;
#else
    const float4 projected_extrude = drawable.matrix * float4(dist / drawable.ratio, 0.0, 0.0);
    const float4 position = applyLayerDepth(drawable.matrix * float4(pos + offset2 / drawable.ratio, 0.0, 1.0) + projected_extrude, projectionVector[uboIndex]);
#endif

    // calculate how much the perspective view squishes or stretches the extrude
    const float extrude_length_without_perspective = length(dist);
    const float extrude_length_with_perspective = length(projected_extrude.xy / position.w * paintParams.units_to_pixels);

    return {
        .position     = position,
#if defined(PROJECTION_GLOBE)
        .tile_x       = antimeridianClipX(extrudedPos, projectionVector[uboIndex]),
#endif
        .width2       = float2(outset, inset),
        .normal       = half2(v_normal),
        .gamma_scale  = half(extrude_length_without_perspective / extrude_length_with_perspective),
        .uv           = v_uv,
#if defined(ROW_BLUR)
        .blur         = half(paint_float(FEATURE_ROWS_ARG, props.blur, row, BLUR_IN_ROW, drawable.blur_t)),
#endif
#if defined(ROW_OPACITY)
        .opacity      = half(opacity),
#endif
    };
}

half4 fragment fragmentMain(FragmentStage in [[stage_in]] MLN_FRAGMENT_BINDINGS) {
#if defined(PROJECTION_GLOBE)
    if (clippedAtAntimeridian(in.tile_x)) {
        discard_fragment();
    }
#endif

#if defined(ROW_BLUR)
    const float blur = float(in.blur);
#else
    const float blur = props.blur;
#endif
#if defined(ROW_OPACITY)
    const float opacity = float(in.opacity);
#else
    const float opacity = props.opacity;
#endif

    // Calculate the distance of the pixel from the line in pixels.
    const float dist = length(in.normal) * in.width2.x;

    // Calculate the antialiasing fade factor. This is either when fading in the
    // line in case of an offset line (v_width2.y) or when fading out (v_width2.x)
    const float blur2 = (blur + 1.0 / paintParams.pixel_ratio) * in.gamma_scale;
    const float alpha = clamp(min(dist - (in.width2.y - blur2), in.width2.x - dist) / blur2, 0.0, 1.0);

    const float4 color = image.sample(image_sampler, in.uv);

    return half4(color * (alpha * opacity));
}
",
            ),
            fast_math: true,
        }
    };
}

pub(crate) const LINE_GRADIENT: MslSource = gradient!(texture);

pub(crate) const LINE_GRADIENT_ROW_BUFFER: MslSource = gradient!(buffer);

/// The pattern lines' program, which reads the rows as `$rows` does.
macro_rules! pattern {
    ($rows:tt) => {
        MslSource {
            vertex_main_function: r"vertexMain",
            fragment_main_function: r"fragmentMain",
            source: concat!(
                line_constants!(),
                feature_rows!($rows),
                row_constants!(),
                r"

struct FragmentStage {
    float4 position [[position, invariant]];
#if defined(PROJECTION_GLOBE)
    float tile_x;
#endif
    float2 width2;
    float linesofar;
    half2 normal;
    half gamma_scale;
    // The line's values that vary by feature in the draw: the same at each
    // of its vertices. A pattern that varies by feature doesn't cross-fade,
    // so it is both the one faded from and the one faded to.
#if defined(ROW_PATTERN)
    float4 pattern [[flat]];
#endif
#if defined(ROW_BLUR)
    half blur [[flat]];
#endif
#if defined(ROW_OPACITY)
    half opacity [[flat]];
#endif
#if defined(ROW_WIDTH)
    float floorwidth [[flat]];
#endif
};

FragmentStage vertex vertexMain(thread const VertexStage vertx [[stage_in]] MLN_VERTEX_BINDINGS) {

    device const LinePatternDrawableUBO& drawable = drawableVector[uboIndex];
",
                feature_row!(),
                r"
    const auto gapwidth = paint_float(FEATURE_ROWS_ARG, props.gapwidth, row, GAPWIDTH_IN_ROW, drawable.gapwidth_t) / 2;
    const auto offset   = paint_float(FEATURE_ROWS_ARG, props.offset, row, OFFSET_IN_ROW, drawable.offset_t) * -1;
    const auto width    = paint_float(FEATURE_ROWS_ARG, props.width, row, WIDTH_IN_ROW, drawable.width_t);
    const float opacity = paint_float(FEATURE_ROWS_ARG, props.opacity, row, OPACITY_IN_ROW, drawable.opacity_t);

    // the distance over which the line edge fades out.
    // Retina devices need a smaller distance to avoid aliasing.
    const float ANTIALIASING = 1.0 / paintParams.pixel_ratio / 2.0;
    const float LINE_DISTANCE_SCALE = 2.0;

    const float2 a_extrude = float2(vertx.data.xy) - 128.0;
    const float linesofar = (floor(vertx.data.z / 4.0) + vertx.data.w * 64.0) * LINE_DISTANCE_SCALE;
    const float2 tile_pos = floor(float2(vertx.pos_normal) * 0.5);

    // x is 1 if it's a round cap, 0 otherwise
    // y is 1 if the normal points up, and -1 if it points down
    // We store these in the least significant bit of a_pos_normal
    const float2 normal = float2(vertx.pos_normal) - 2.0 * tile_pos;
    const float2 v_normal = float2(normal.x, normal.y * 2.0 - 1.0);
",
                translated_pos!(),
                r"
    const float halfwidth = width / 2.0;
    const float inset = gapwidth + (gapwidth > 0.0 ? ANTIALIASING : 0.0);
    const float outset = gapwidth + halfwidth * (gapwidth > 0.0 ? 2.0 : 1.0) + (halfwidth == 0.0 ? 0.0 : ANTIALIASING);
",
                cull!(),
                r"

    // Scale the extrusion vector down to a normal and then up by the line width of this vertex.
    const float2 dist = outset * a_extrude * LINE_NORMAL_SCALE;

    // Offset the line to the side: along the miter vector of a join, which
    // every vertex of the join shares, and the vertex's normal elsewhere.
    const float2 offset2 = offset * float2(vertx.offset_normal) * LINE_NORMAL_SCALE * v_normal.y;

#if defined(PROJECTION_GLOBE)
    const float adjustedThickness = projectLineThickness(pos.y, projectionVector[uboIndex]);
    const float4 projected_no_extrude = projectTile(pos + offset2 / drawable.ratio * adjustedThickness, projectionVector[uboIndex]);
    const float2 extrudedPos = pos + (offset2 + dist) / drawable.ratio * adjustedThickness;
    const float4 position = projectTile(extrudedPos, projectionVector[uboIndex]);
    const float4 projected_extrude = position - projected_no_extrude;
#else
    const float4 projected_extrude = drawable.matrix * float4(dist / drawable.ratio, 0.0, 0.0);
    const float4 position = applyLayerDepth(drawable.matrix * float4(pos + offset2 / drawable.ratio, 0.0, 1.0) + projected_extrude, projectionVector[uboIndex]);
#endif

    // calculate how much the perspective view squishes or stretches the extrude
    const float extrude_length_without_perspective = length(dist);
    const float extrude_length_with_perspective = length(projected_extrude.xy / position.w * paintParams.units_to_pixels);

    return {
        .position     = position,
#if defined(PROJECTION_GLOBE)
        .tile_x       = antimeridianClipX(extrudedPos, projectionVector[uboIndex]),
#endif
        .width2       = float2(outset, inset),
        .normal       = half2(v_normal),
        .gamma_scale  = half(extrude_length_without_perspective / extrude_length_with_perspective),
        .linesofar    = linesofar,
#if defined(ROW_PATTERN)
        .pattern      = paint_quad(FEATURE_ROWS_ARG, drawable.pattern_from, row, PATTERN_IN_ROW),
#endif
#if defined(ROW_BLUR)
        .blur         = half(paint_float(FEATURE_ROWS_ARG, props.blur, row, BLUR_IN_ROW, drawable.blur_t)),
#endif
#if defined(ROW_OPACITY)
        .opacity      = half(opacity),
#endif
#if defined(ROW_WIDTH)
        // The floor width, from the width's values.
        .floorwidth   = paint_float(FEATURE_ROWS_ARG, props.floorwidth, row, WIDTH_IN_ROW, drawable.floorwidth_t),
#endif
    };
}

half4 fragment fragmentMain(FragmentStage in [[stage_in]] MLN_FRAGMENT_BINDINGS) {

#if defined(PROJECTION_GLOBE)
    if (clippedAtAntimeridian(in.tile_x)) {
        discard_fragment();
    }
#endif

    device const LinePatternTilePropsUBO& tileProps = tilePropsVector[uboIndex];

#if defined(ROW_BLUR)
    const float blur = float(in.blur);
#else
    const float blur = props.blur;
#endif
#if defined(ROW_OPACITY)
    const float opacity = float(in.opacity);
#else
    const float opacity = props.opacity;
#endif
#if defined(ROW_PATTERN)
    const auto pattern_from = in.pattern;
    const auto pattern_to   = in.pattern;
#else
    const auto pattern_from = float4(tileProps.pattern_from);
    const auto pattern_to   = float4(tileProps.pattern_to);
#endif
#if defined(ROW_WIDTH)
    const float floorwidth = in.floorwidth;
#else
    const float floorwidth = props.floorwidth;
#endif

    const float2 pattern_tl_a = pattern_from.xy;
    const float2 pattern_br_a = pattern_from.zw;
    const float2 pattern_tl_b = pattern_to.xy;
    const float2 pattern_br_b = pattern_to.zw;

    const float pixelRatio = tileProps.scale.x;
    const float tileZoomRatio = tileProps.scale.y;
    const float fromScale = tileProps.scale.z;
    const float toScale = tileProps.scale.w;

    const float2 display_size_a = float2((pattern_br_a.x - pattern_tl_a.x) / pixelRatio, (pattern_br_a.y - pattern_tl_a.y) / pixelRatio);
    const float2 display_size_b = float2((pattern_br_b.x - pattern_tl_b.x) / pixelRatio, (pattern_br_b.y - pattern_tl_b.y) / pixelRatio);

    const float2 pattern_size_a = float2(display_size_a.x * fromScale / tileZoomRatio, display_size_a.y);
    const float2 pattern_size_b = float2(display_size_b.x * toScale / tileZoomRatio, display_size_b.y);

    const float aspect_a = display_size_a.y / floorwidth;
    const float aspect_b = display_size_b.y / floorwidth;

    // Calculate the distance of the pixel from the line in pixels.
    const float dist = length(in.normal) * in.width2.x;

    // Calculate the antialiasing fade factor. This is either when fading in
    // the line in case of an offset line (in.width2.y) or when fading out
    // (in.width2.x)
    const float blur2 = (blur + 1.0 / paintParams.pixel_ratio) * in.gamma_scale;
    const float alpha = clamp(min(dist - (in.width2.y - blur2), in.width2.x - dist) / blur2, 0.0, 1.0);

    const float y = 0.5 * in.normal.y + 0.5;

    const float2 texel_size = 1.0 / tileProps.texsize;
    const float2 half_texel = 0.5 * texel_size;
    // A crossfade at 0 or 1 shows one pattern, so skip the other.
    float4 color_a = float4(0.0);
    if (tileProps.fade < 1.0) {
        const float x_a = glMod(in.linesofar / pattern_size_a.x * aspect_a, 1.0);
        float2 pos_a = atlas_pos((pattern_tl_a - 1.0) * texel_size, (pattern_br_a - pattern_tl_a + 2.0) * texel_size * float2(x_a, y));
        pos_a = clamp(pos_a, (pattern_tl_a - 1.0) * texel_size + half_texel, (pattern_br_a + 1.0) * texel_size - half_texel);
        color_a = image.sample(image_sampler, pos_a);
    }
    float4 color_b = float4(0.0);
    if (tileProps.fade > 0.0) {
        const float x_b = glMod(in.linesofar / pattern_size_b.x * aspect_b, 1.0);
        float2 pos_b = atlas_pos((pattern_tl_b - 1.0) * texel_size, (pattern_br_b - pattern_tl_b + 2.0) * texel_size * float2(x_b, y));
        pos_b = clamp(pos_b, (pattern_tl_b - 1.0) * texel_size + half_texel, (pattern_br_b + 1.0) * texel_size - half_texel);
        color_b = image.sample(image_sampler, pos_b);
    }

    const float4 color = mix(color_a, color_b, tileProps.fade);

    return half4(color * alpha * opacity);
}
",
            ),
            fast_math: true,
        }
    };
}

pub(crate) const LINE_PATTERN: MslSource = pattern!(texture);

pub(crate) const LINE_PATTERN_ROW_BUFFER: MslSource = pattern!(buffer);

/// The dashed lines' program, which reads the rows as `$rows` does.
macro_rules! sdf {
    ($rows:tt) => {
        MslSource {
            vertex_main_function: r"vertexMain",
            fragment_main_function: r"fragmentMain",
            source: concat!(
                line_constants!(),
                feature_rows!($rows),
                row_constants!(),
                r"

struct FragmentStage {
    float4 position [[position, invariant]];
#if defined(PROJECTION_GLOBE)
    float tile_x;
#endif
    float2 width2;
    float2 normal;
    float2 tex_a;
    float2 tex_b;
    half gamma_scale;
    // The line's values that vary by feature in the draw, and its dash
    // length where its dash array does: the same at each of its vertices.
#if defined(ROW_COLOR)
    float4 color [[flat]];
#endif
#if defined(ROW_BLUR)
    float blur [[flat]];
#endif
#if defined(ROW_OPACITY)
    float opacity [[flat]];
#endif
#if defined(ROW_FLOORWIDTH)
    float floorwidth [[flat]];
#endif
#if defined(ROW_DASHARRAY)
    float dash_width [[flat]];
#endif
};

FragmentStage vertex vertexMain(thread const VertexStage vertx [[stage_in]] MLN_VERTEX_BINDINGS) {

    device const LineSDFDrawableUBO& drawable = drawableVector[uboIndex];
",
                feature_row!(),
                r"
    const auto gapwidth = paint_float(FEATURE_ROWS_ARG, props.gapwidth, row, GAPWIDTH_IN_ROW, drawable.gapwidth_t) / 2.0;
    const auto offset   = paint_float(FEATURE_ROWS_ARG, props.offset, row, OFFSET_IN_ROW, drawable.offset_t) * -1.0;
    const auto width    = paint_float(FEATURE_ROWS_ARG, props.width, row, WIDTH_IN_ROW, drawable.width_t);
    const float opacity = paint_float(FEATURE_ROWS_ARG, props.opacity, row, OPACITY_IN_ROW, drawable.opacity_t);
    const auto floorwidth = paint_float(FEATURE_ROWS_ARG, props.floorwidth, row, FLOORWIDTH_IN_ROW, drawable.floorwidth_t);

    // the distance over which the line edge fades out.
    // Retina devices need a smaller distance to avoid aliasing.
    const float ANTIALIASING = 1.0 / paintParams.pixel_ratio / 2.0;
    const float LINE_DISTANCE_SCALE = 2.0;

    const float2 a_extrude = float2(vertx.data.xy) - 128.0;
    float linesofar = (floor(float(vertx.data.z) / 4.0) + float(vertx.data.w) * 64.0) * LINE_DISTANCE_SCALE;
    const float2 tile_pos = floor(float2(vertx.pos_normal) * 0.5);

    // x is 1 if it's a round cap, 0 otherwise
    // y is 1 if the normal points up, and -1 if it points down
    // We store these in the least significant bit of a_pos_normal
    const float2 normal = float2(vertx.pos_normal) - 2.0 * tile_pos;
    const float2 v_normal = float2(normal.x, normal.y * 2.0 - 1.0);
",
                translated_pos!(),
                r"
    const float halfwidth = width / 2.0;
    const float inset = gapwidth + (gapwidth > 0.0 ? ANTIALIASING : 0.0);
    const float outset = gapwidth + halfwidth * (gapwidth > 0.0 ? 2.0 : 1.0) + (halfwidth == 0.0 ? 0.0 : ANTIALIASING);
",
                cull!(),
                r"

    // Scale the extrusion vector down to a normal and then up by the line width of this vertex.
    const float2 dist = outset * a_extrude * LINE_NORMAL_SCALE;

    // Offset the line to the side: along the miter vector of a join, which
    // every vertex of the join shares, and the vertex's normal elsewhere.
    const float2 offset2 = offset * float2(vertx.offset_normal) * LINE_NORMAL_SCALE * v_normal.y;

#if defined(PROJECTION_GLOBE)
    const float adjustedThickness = projectLineThickness(pos.y, projectionVector[uboIndex]);
    const float4 projected_no_extrude = projectTile(pos + offset2 / drawable.ratio * adjustedThickness, projectionVector[uboIndex]);
    const float2 extrudedPos = pos + (offset2 + dist) / drawable.ratio * adjustedThickness;
    const float4 position = projectTile(extrudedPos, projectionVector[uboIndex]);
    const float4 projected_extrude = position - projected_no_extrude;
#else
    const float4 projected_extrude = drawable.matrix * float4(dist / drawable.ratio, 0.0, 0.0);
    const float4 position = applyLayerDepth(drawable.matrix * float4(pos + offset2 / drawable.ratio, 0.0, 1.0) + projected_extrude, projectionVector[uboIndex]);
#endif

    // calculate how much the perspective view squishes or stretches the extrude
    const float extrude_length_without_perspective = length(dist);
    const float extrude_length_with_perspective = length(projected_extrude.xy / position.w * paintParams.units_to_pixels);
",
                dash_patterns!(),
                r"
    return {
        .position     = position,
#if defined(PROJECTION_GLOBE)
        .tile_x       = antimeridianClipX(extrudedPos, projectionVector[uboIndex]),
#endif
        .width2       = float2(outset, inset),
        .normal       = v_normal,
        .tex_a        = float2(linesofar * patternscale_a.x / floorwidth, v_normal.y * patternscale_a.y + tex_y_a),
        .tex_b        = float2(linesofar * patternscale_b.x / floorwidth, v_normal.y * patternscale_b.y + tex_y_b),
        .gamma_scale  = half(extrude_length_without_perspective / extrude_length_with_perspective),
#if defined(ROW_COLOR)
        .color        = paint_color(FEATURE_ROWS_ARG, props.color, row, COLOR_IN_ROW, drawable.color_t),
#endif
#if defined(ROW_BLUR)
        .blur         = paint_float(FEATURE_ROWS_ARG, props.blur, row, BLUR_IN_ROW, drawable.blur_t),
#endif
#if defined(ROW_OPACITY)
        .opacity      = opacity,
#endif
#if defined(ROW_FLOORWIDTH)
        .floorwidth   = floorwidth,
#endif
#if defined(ROW_DASHARRAY)
        .dash_width   = dash_width,
#endif
    };
}

half4 fragment fragmentMain(FragmentStage in [[stage_in]] MLN_FRAGMENT_BINDINGS) {

#if defined(PROJECTION_GLOBE)
    if (clippedAtAntimeridian(in.tile_x)) {
        discard_fragment();
    }
#endif

    device const LineSDFTilePropsUBO& tileProps = tilePropsVector[uboIndex];

#if defined(ROW_COLOR)
    const float4 color = in.color;
#else
    const auto color     = props.color;
#endif
#if defined(ROW_BLUR)
    const float blur = in.blur;
#else
    const float blur = props.blur;
#endif
#if defined(ROW_OPACITY)
    const float opacity = in.opacity;
#else
    const float opacity = props.opacity;
#endif
#if defined(ROW_FLOORWIDTH)
    const float floorwidth = in.floorwidth;
#else
    const auto floorwidth = props.floorwidth;
#endif
#if defined(ROW_DASHARRAY)
    const float sdfgamma = tileProps.sdfgamma / in.dash_width;
#else
    const float sdfgamma = tileProps.sdfgamma;
#endif

    // Calculate the distance of the pixel from the line in pixels.
    const float dist = length(in.normal) * in.width2.x;

    // Calculate the antialiasing fade factor. This is either when fading in the
    // line in case of an offset line (`v_width2.y`) or when fading out (`v_width2.x`)
    const float blur2 = (blur + 1.0 / paintParams.pixel_ratio) * in.gamma_scale;

    const float sdfdist_a = image.sample(image_sampler, in.tex_a).a;
    const float sdfdist_b = image.sample(image_sampler, in.tex_b).a;
    const float sdfdist = mix(sdfdist_a, sdfdist_b, tileProps.mix);
    const float alpha = clamp(min(dist - (in.width2.y - blur2), in.width2.x - dist) / blur2, 0.0, 1.0) *
                        smoothstep(0.5 - sdfgamma / floorwidth, 0.5 + sdfgamma / floorwidth, sdfdist);

    return half4(color * (alpha * opacity));
}
",
            ),
            fast_math: true,
        }
    };
}

pub(crate) const LINE_SDF: MslSource = sdf!(texture);

pub(crate) const LINE_SDF_ROW_BUFFER: MslSource = sdf!(buffer);

/// The plain lines' program, which reads the rows as `$rows` does.
macro_rules! plain {
    ($rows:tt) => {
        MslSource {
            vertex_main_function: r"vertexMain",
            fragment_main_function: r"fragmentMain",
            source: concat!(
                line_constants!(),
                feature_rows!($rows),
                row_constants!(),
                r"

struct FragmentStage {
    float4 position [[position, invariant]];
#if defined(PROJECTION_GLOBE)
    float tile_x;
#endif
    float2 width2;
    float2 normal;
    half gamma_scale;
    // The line's values that vary by feature in the draw: the same at each
    // of its vertices.
#if defined(ROW_COLOR)
    float4 color [[flat]];
#endif
#if defined(ROW_BLUR)
    float blur [[flat]];
#endif
#if defined(ROW_OPACITY)
    float opacity [[flat]];
#endif
};

FragmentStage vertex vertexMain(thread const VertexStage vertx [[stage_in]] MLN_VERTEX_BINDINGS) {

    device const LineDrawableUBO& drawable = drawableVector[uboIndex];
",
                feature_row!(inline),
                r"
    const auto gapwidth = paint_float(FEATURE_ROWS_ARG, props.gapwidth, row, GAPWIDTH_IN_ROW, drawable.gapwidth_t) / 2;
    const auto offset   = paint_float(FEATURE_ROWS_ARG, props.offset, row, OFFSET_IN_ROW, drawable.offset_t) * -1;
    const auto width    = paint_float(FEATURE_ROWS_ARG, props.width, row, WIDTH_IN_ROW, drawable.width_t);
    const float opacity = paint_float(FEATURE_ROWS_ARG, props.opacity, row, OPACITY_IN_ROW, drawable.opacity_t);

    // the distance over which the line edge fades out.
    // Retina devices need a smaller distance to avoid aliasing.
    const float ANTIALIASING = 1.0 / paintParams.pixel_ratio / 2.0;

    const float2 a_extrude = float2(vertx.data.xy) - 128.0;
    const float2 tile_pos = floor(float2(vertx.pos_normal) * 0.5);

    // x is 1 if it's a round cap, 0 otherwise
    // y is 1 if the normal points up, and -1 if it points down
    // We store these in the least significant bit of a_pos_normal
    const float2 normal = float2(vertx.pos_normal) - 2.0 * tile_pos;
    const float2 v_normal = float2(normal.x, normal.y * 2.0 - 1.0);
",
                translated_pos!(),
                r"
    const float halfwidth = width / 2.0;
    const float inset = gapwidth + (gapwidth > 0.0 ? ANTIALIASING : 0.0);
    const float outset = gapwidth + halfwidth * (gapwidth > 0.0 ? 2.0 : 1.0) + (halfwidth == 0.0 ? 0.0 : ANTIALIASING);
",
                cull!(),
                r"

    // Scale the extrusion vector down to a normal and then up by the line width of this vertex.
    const float2 dist = outset * a_extrude * LINE_NORMAL_SCALE;

    // Offset the line to the side: along the miter vector of a join, which
    // every vertex of the join shares, and the vertex's normal elsewhere.
    const float2 offset2 = offset * float2(vertx.offset_normal) * LINE_NORMAL_SCALE * v_normal.y;

#if defined(PROJECTION_GLOBE)
    const float adjustedThickness = projectLineThickness(pos.y, projectionVector[uboIndex]);
    const float4 projected_no_extrude = projectTile(pos + offset2 / drawable.ratio * adjustedThickness, projectionVector[uboIndex]);
    const float2 extrudedPos = pos + (offset2 + dist) / drawable.ratio * adjustedThickness;
    const float4 position = projectTile(extrudedPos, projectionVector[uboIndex]);
    const float4 projected_extrude = position - projected_no_extrude;
#else
    const float4 projected_extrude = drawable.matrix * float4(dist / drawable.ratio, 0.0, 0.0);
    const float4 position = applyLayerDepth(drawable.matrix * float4(pos + offset2 / drawable.ratio, 0.0, 1.0) + projected_extrude, projectionVector[uboIndex]);
#endif

    // calculate how much the perspective view squishes or stretches the extrude
    const float extrude_length_without_perspective = length(dist);
    const float extrude_length_with_perspective = length(projected_extrude.xy / position.w * paintParams.units_to_pixels);

    return {
        .position     = position,
#if defined(PROJECTION_GLOBE)
        .tile_x       = antimeridianClipX(extrudedPos, projectionVector[uboIndex]),
#endif
        .width2       = float2(outset, inset),
        .normal       = v_normal,
        .gamma_scale  = half(extrude_length_without_perspective / extrude_length_with_perspective),
#if defined(ROW_COLOR)
        .color        = paint_color(FEATURE_ROWS_ARG, props.color, row, COLOR_IN_ROW, drawable.color_t),
#endif
#if defined(ROW_BLUR)
        .blur         = paint_float(FEATURE_ROWS_ARG, props.blur, row, BLUR_IN_ROW, drawable.blur_t),
#endif
#if defined(ROW_OPACITY)
        .opacity      = opacity,
#endif
    };
}

half4 fragment fragmentMain(FragmentStage in [[stage_in]] MLN_FRAGMENT_BINDINGS) {
#if defined(PROJECTION_GLOBE)
    if (clippedAtAntimeridian(in.tile_x)) {
        discard_fragment();
    }
#endif

#if defined(ROW_COLOR)
    const float4 color = in.color;
#else
    const auto color     = props.color;
#endif
#if defined(ROW_BLUR)
    const float blur = in.blur;
#else
    const float blur = props.blur;
#endif
#if defined(ROW_OPACITY)
    const float opacity = in.opacity;
#else
    const float opacity = props.opacity;
#endif

    // Calculate the distance of the pixel from the line in pixels.
    const float dist = length(in.normal) * in.width2.x;

    // Calculate the antialiasing fade factor. This is either when fading in the
    // line in case of an offset line (v_width2.y) or when fading out (v_width2.x)
    const float blur2 = (blur + 1.0 / paintParams.pixel_ratio) * in.gamma_scale;
    const float alpha = clamp(min(dist - (in.width2.y - blur2), in.width2.x - dist) / blur2, 0.0, 1.0);

    return half4(color * (alpha * opacity));
}
",
            ),
            fast_math: true,
        }
    };
}

pub(crate) const LINE: MslSource = plain!(texture);

pub(crate) const LINE_ROW_BUFFER: MslSource = plain!(buffer);
