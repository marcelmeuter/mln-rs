//! The GLSL (for Vulkan, D3D12, OpenGL, and OpenGL ES) of the lines'
//! programs.

use mln_engine::draw::rows::glsl::feature_rows;
use mln_gfx::shaders::block::{Block, UniformBlock};
use mln_gfx::shaders::source::Precision::{self, Low, Medium};
use mln_gfx::shaders::source::{GlslEsDeclarations, GlslEsSource, GlslSource};

use super::ubo::{
    LineDrawableUBO, LineEvaluatedPropsUBO, LineGradientDrawableUBO, LinePatternDrawableUBO, LinePatternTilePropsUBO,
    LineSDFDrawableUBO,
};

/// The precisions of the members of the lines' evaluated properties.
const LINE_PROPS: [(&Block, Precision, &[&str]); 2] = [
    (LineEvaluatedPropsUBO::BLOCK, Medium, &["gapwidth", "width"]),
    (LineEvaluatedPropsUBO::BLOCK, Low, &["blur", "opacity", "offset", "floorwidth"]),
];

/// The textures the lines' programs sample at `highp`: their rows.
const HIGHP_SAMPLERS: &[&str] = &["feature_rows"];

/// The precisions of the plain lines' values.
const LINE_DECLARATIONS: GlslEsDeclarations = GlslEsDeclarations {
    members: &[
        (LineDrawableUBO::BLOCK, Medium, &["ratio"]),
        (LineDrawableUBO::BLOCK, Low, &["color_t", "blur_t", "opacity_t", "gapwidth_t", "offset_t", "width_t"]),
        LINE_PROPS[0],
        LINE_PROPS[1],
    ],
    attributes: &[],
    highp_samplers: HIGHP_SAMPLERS,
};

/// The precisions of the gradient lines' values.
const LINE_GRADIENT_DECLARATIONS: GlslEsDeclarations = GlslEsDeclarations {
    members: &[
        (LineGradientDrawableUBO::BLOCK, Medium, &["ratio"]),
        (LineGradientDrawableUBO::BLOCK, Low, &["blur_t", "opacity_t", "gapwidth_t", "offset_t", "width_t"]),
        LINE_PROPS[0],
        LINE_PROPS[1],
    ],
    attributes: &[],
    highp_samplers: HIGHP_SAMPLERS,
};

/// The precisions of the pattern lines' values.
const LINE_PATTERN_DECLARATIONS: GlslEsDeclarations = GlslEsDeclarations {
    members: &[
        (LinePatternDrawableUBO::BLOCK, Medium, &["ratio"]),
        (
            LinePatternDrawableUBO::BLOCK,
            Low,
            &["blur_t", "opacity_t", "gapwidth_t", "offset_t", "width_t", "floorwidth_t"],
        ),
        (LinePatternTilePropsUBO::BLOCK, Medium, &["scale"]),
        LINE_PROPS[0],
        LINE_PROPS[1],
    ],
    attributes: &[],
    highp_samplers: HIGHP_SAMPLERS,
};

/// The precisions of the members of the dashed lines' draws.
const LINE_SDF_DRAWABLE: [(&Block, Precision, &[&str]); 2] = [
    (LineSDFDrawableUBO::BLOCK, Medium, &["ratio"]),
    (
        LineSDFDrawableUBO::BLOCK,
        Low,
        &["color_t", "blur_t", "opacity_t", "gapwidth_t", "offset_t", "width_t", "floorwidth_t"],
    ),
];

/// The precisions of the dashed lines' values.
const LINE_SDF_DECLARATIONS: GlslEsDeclarations = GlslEsDeclarations {
    members: &[LINE_SDF_DRAWABLE[0], LINE_SDF_DRAWABLE[1], LINE_PROPS[0], LINE_PROPS[1]],
    attributes: &[],
    highp_samplers: HIGHP_SAMPLERS,
};

/// The line programs' `LINE_NORMAL_SCALE`.
macro_rules! line_constants {
    () => {
        r#"
// The maximum allowed miter limit is 2.0 at the moment. The extrude normal is stored
// in a byte (-128..127). We scale regular normals up to length 63, but there are also
// "special" normals that have a bigger length (of up to 126 in this case).
#define LINE_NORMAL_SCALE (1.0 / 63.0)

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
#ifdef ROW_COLOR
#define COLOR_IN_ROW ROW_COLOR
#else
#define COLOR_IN_ROW 0xffffffffu
#endif
#ifdef ROW_BLUR
#define BLUR_IN_ROW ROW_BLUR
#else
#define BLUR_IN_ROW 0xffffffffu
#endif
#ifdef ROW_OPACITY
#define OPACITY_IN_ROW ROW_OPACITY
#else
#define OPACITY_IN_ROW 0xffffffffu
#endif
#ifdef ROW_GAPWIDTH
#define GAPWIDTH_IN_ROW ROW_GAPWIDTH
#else
#define GAPWIDTH_IN_ROW 0xffffffffu
#endif
#ifdef ROW_OFFSET
#define OFFSET_IN_ROW ROW_OFFSET
#else
#define OFFSET_IN_ROW 0xffffffffu
#endif
#ifdef ROW_WIDTH
#define WIDTH_IN_ROW ROW_WIDTH
#else
#define WIDTH_IN_ROW 0xffffffffu
#endif
#ifdef ROW_FLOORWIDTH
#define FLOORWIDTH_IN_ROW ROW_FLOORWIDTH
#else
#define FLOORWIDTH_IN_ROW 0xffffffffu
#endif
#ifdef ROW_PATTERN
#define PATTERN_IN_ROW ROW_PATTERN
#else
#define PATTERN_IN_ROW 0xffffffffu
#endif
"
    };
}

/// The row of the vertex's feature, `row`, in a variant that reads rows,
/// and 0, which the paint functions ignore, in one that doesn't. A table's
/// row number is in the high half of `a_feature`, which also holds the
/// vertex's offset direction, unless the vertex has a stream of its own for
/// it (`FEATURE_STREAM`).
/// `feature_row!(inline)`, in a program whose block has an inline row,
/// reads that row instead in a variant that has one (`ROW_INLINE`).
macro_rules! feature_row {
    () => {
        r"
#if defined(FEATURE_STREAM)
    Row row = load_row(a_feature, ROW_QUADS);
#elif defined(FEATURE_ROWS)
    Row row = load_row(a_feature >> 16u, ROW_QUADS);
#else
    highp uint row = 0u;
#endif
"
    };
    (inline) => {
        concat!(
            r"
#if defined(ROW_INLINE)
    Row row = Row(0u, MLN_ELEM(drawableVector).inline_row[0], MLN_ELEM(drawableVector).inline_row[1]);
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
#ifdef ROW_TRANSLATE
    // The feature's own translation, in pixels, to tile units.
    highp vec4 translate = paint_quad(vec4(0.0), row, ROW_TRANSLATE);
    highp vec4 translate_matrix = MLN_PROJECTION.translate_matrix;
    vec2 pos = tile_pos + mat2(translate_matrix.xy, translate_matrix.zw) *
                          mix(translate.xy, translate.zw, MLN_ELEM(drawableVector).translate_t);
#else
    vec2 pos = tile_pos;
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
#ifdef PER_FEATURE
    if (opacity <= 0.0 || outset == 0.0) {
        gl_Position = vec4(2.0, 2.0, 2.0, 1.0);
        return;
    }
#endif
"
    };
}

/// A dashed vertex stage's patterns: where the dash array differs by
/// feature (`ROW_DASHARRAY`), the feature's pattern in the bucket's dash
/// atlas, its middle row, row span and length (`v_dash_width`), from its
/// row; otherwise the draw's.
macro_rules! dash_patterns {
    () => {
        r"
    highp vec2 patternscale_a = MLN_ELEM(drawableVector).patternscale_a;
    highp vec2 patternscale_b = MLN_ELEM(drawableVector).patternscale_b;
    highp float tex_y_a = MLN_ELEM(drawableVector).tex_y_a;
    highp float tex_y_b = MLN_ELEM(drawableVector).tex_y_b;
#ifdef ROW_DASHARRAY
    highp vec4 dash = row_quad(row, ROW_DASHARRAY);
    highp float atlas_height = MLN_ELEM(drawableVector).atlas_height;
    patternscale_a = vec2(MLN_ELEM(drawableVector).patternscale_a.x / dash.z, -dash.y / 2.0 / atlas_height);
    patternscale_b = vec2(MLN_ELEM(drawableVector).patternscale_b.x / dash.z, patternscale_a.y);
    tex_y_a = (dash.x + 0.5) / atlas_height;
    tex_y_b = tex_y_a;
    v_dash_width = dash.z;
#endif
"
    };
}

/// The vertex stage of the plain lines, which reads the rows as `$rows`
/// does.
macro_rules! line_vertex {
    ($rows:tt) => {
        concat!(
            line_constants!(),
            feature_rows!($rows),
            row_constants!(),
            r"

MLN_LOC(0) out vec2 v_normal;
MLN_LOC(1) out vec2 v_width2;
MLN_LOC(2) out float v_gamma_scale;

// The line's values that vary by feature in the draw: the same at each of
// its vertices.
#ifdef ROW_COLOR
MLN_LOC(3) flat out highp vec4 v_color;
#endif
#ifdef ROW_BLUR
MLN_LOC(4) flat out lowp float v_blur;
#endif
#ifdef ROW_OPACITY
MLN_LOC(5) flat out lowp float v_opacity;
#endif

#ifdef PROJECTION_GLOBE
MLN_LOC(6) out highp float v_tile_x;
#endif

void main() {
",
            feature_row!(inline),
            r"
    mediump float gapwidth = paint_float(props.gapwidth, row, GAPWIDTH_IN_ROW,
                                         MLN_ELEM(drawableVector).gapwidth_t) / 2.0;
    lowp float offset = paint_float(props.offset, row, OFFSET_IN_ROW,
                                    MLN_ELEM(drawableVector).offset_t) * -1.0;
    mediump float width = paint_float(props.width, row, WIDTH_IN_ROW,
                                      MLN_ELEM(drawableVector).width_t);
    float opacity = paint_float(props.opacity, row, OPACITY_IN_ROW, MLN_ELEM(drawableVector).opacity_t);

    // the distance over which the line edge fades out.
    // Retina devices need a smaller distance to avoid aliasing.
    float ANTIALIASING = 1.0 / paintParams.pixel_ratio / 2.0;

    vec2 a_extrude = vec2(a_data.xy) - 128.0;
    vec2 pos_normal = vec2(a_pos_normal);
    vec2 tile_pos = floor(pos_normal * 0.5);

    // x is 1 if it's a round cap, 0 otherwise
    // y is 1 if the normal points up, and -1 if it points down
    // We store these in the least significant bit of a_pos_normal
    mediump vec2 normal = pos_normal - 2.0 * tile_pos;
    normal.y = normal.y * 2.0 - 1.0;
    v_normal = normal;
",
            translated_pos!(),
            r"
    float halfwidth = width / 2.0;

    float inset = gapwidth + (gapwidth > 0.0 ? ANTIALIASING : 0.0);
    float outset = gapwidth + halfwidth * (gapwidth > 0.0 ? 2.0 : 1.0) + (halfwidth == 0.0 ? 0.0 : ANTIALIASING);
",
            cull!(),
            r"
#ifdef ROW_COLOR
    v_color = paint_color(props.color, row, COLOR_IN_ROW, MLN_ELEM(drawableVector).color_t);
#endif
#ifdef ROW_BLUR
    v_blur = paint_float(props.blur, row, BLUR_IN_ROW, MLN_ELEM(drawableVector).blur_t);
#endif
#ifdef ROW_OPACITY
    v_opacity = opacity;
#endif

    // Scale the extrusion vector down to a normal and then up by the line width
    // of this vertex.
    mediump vec2 dist = outset * a_extrude * LINE_NORMAL_SCALE;

    // Offset the line to the side: along the miter vector of a join, which
    // every vertex of the join shares, and the vertex's normal elsewhere.
    mediump vec2 offset2 = offset * vec2(a_offset_normal) * LINE_NORMAL_SCALE * normal.y;

    mediump float ratio = MLN_ELEM(drawableVector).ratio;
#ifdef PROJECTION_GLOBE
    float adjustedThickness = projectLineThickness(pos.y);
    vec4 projected_no_extrude = projectTile(pos + offset2 / ratio * adjustedThickness);
    vec2 extrudedPos = pos + (offset2 + dist) / ratio * adjustedThickness;
    gl_Position = projectTile(extrudedPos);
    v_tile_x = antimeridianClipX(extrudedPos);
    vec4 projected_extrude = gl_Position - projected_no_extrude;
#else
    vec4 projected_extrude = MLN_ELEM(drawableVector).matrix * vec4(dist / ratio, 0.0, 0.0);
    gl_Position = applyLayerDepth(MLN_ELEM(drawableVector).matrix * vec4(pos + offset2 / ratio, 0.0, 1.0) + projected_extrude);
#endif

    // calculate how much the perspective view squishes or stretches the extrude
    float extrude_length_without_perspective = length(dist);
    float extrude_length_with_perspective = length(projected_extrude.xy / gl_Position.w * paintParams.units_to_pixels);
    v_gamma_scale = extrude_length_without_perspective / extrude_length_with_perspective;

    v_width2 = vec2(outset, inset);
}
",
        )
    };
}

const LINE_FRAGMENT: &str = r"

MLN_LOC(0) in vec2 v_normal;
MLN_LOC(1) in vec2 v_width2;
MLN_LOC(2) in float v_gamma_scale;

#ifdef ROW_COLOR
MLN_LOC(3) flat in highp vec4 v_color;
#endif
#ifdef ROW_BLUR
MLN_LOC(4) flat in lowp float v_blur;
#endif
#ifdef ROW_OPACITY
MLN_LOC(5) flat in lowp float v_opacity;
#endif

#ifdef PROJECTION_GLOBE
MLN_LOC(6) in highp float v_tile_x;
#endif

void main() {
#ifdef PROJECTION_GLOBE
    if (clippedAtAntimeridian(v_tile_x)) {
        discard;
    }
#endif

#ifdef ROW_COLOR
    highp vec4 color = v_color;
#else
    highp vec4 color = props.color;
#endif
#ifdef ROW_BLUR
    lowp float blur = v_blur;
#else
    lowp float blur = props.blur;
#endif
#ifdef ROW_OPACITY
    lowp float opacity = v_opacity;
#else
    lowp float opacity = props.opacity;
#endif

    // Calculate the distance of the pixel from the line in pixels.
    float dist = length(v_normal) * v_width2.s;

    // Calculate the antialiasing fade factor. This is either when fading in
    // the line in case of an offset line (v_width2.t) or when fading out
    // (v_width2.s)
    float blur2 = (blur + 1.0 / paintParams.pixel_ratio) * v_gamma_scale;
    float alpha = clamp(min(dist - (v_width2.t - blur2), v_width2.s - dist) / blur2, 0.0, 1.0);

    fragColor = color * (alpha * opacity);
}
";

pub(crate) const LINE: GlslSource = GlslSource { vertex: line_vertex!(texture), fragment: LINE_FRAGMENT };

pub(crate) const LINE_ES: GlslEsSource = LINE.es(&LINE_DECLARATIONS);

pub(crate) const LINE_ROW_BUFFER: GlslSource = GlslSource { vertex: line_vertex!(buffer), fragment: LINE_FRAGMENT };

/// The vertex stage of the gradient lines, which reads the rows as `$rows`
/// does.
macro_rules! gradient_vertex {
    ($rows:tt) => {
        concat!(
            line_constants!(),
            feature_rows!($rows),
            row_constants!(),
            r"

MLN_LOC(0) out vec2 v_normal;
MLN_LOC(1) out vec2 v_width2;
MLN_LOC(2) out float v_gamma_scale;
MLN_LOC(3) out highp vec2 v_uv;

// The line's values that vary by feature in the draw: the same at each of
// its vertices.
#ifdef ROW_BLUR
MLN_LOC(4) flat out lowp float v_blur;
#endif
#ifdef ROW_OPACITY
MLN_LOC(5) flat out lowp float v_opacity;
#endif

#ifdef PROJECTION_GLOBE
MLN_LOC(6) out highp float v_tile_x;
#endif

void main() {
",
            feature_row!(inline),
            r"
    mediump float gapwidth = paint_float(props.gapwidth, row, GAPWIDTH_IN_ROW,
                                         MLN_ELEM(drawableVector).gapwidth_t) / 2.0;
    lowp float offset = paint_float(props.offset, row, OFFSET_IN_ROW,
                                    MLN_ELEM(drawableVector).offset_t) * -1.0;
    mediump float width = paint_float(props.width, row, WIDTH_IN_ROW,
                                      MLN_ELEM(drawableVector).width_t);
    float opacity = paint_float(props.opacity, row, OPACITY_IN_ROW, MLN_ELEM(drawableVector).opacity_t);

    // the distance over which the line edge fades out.
    // Retina devices need a smaller distance to avoid aliasing.
    float ANTIALIASING = 1.0 / paintParams.pixel_ratio / 2.0;

    vec4 data = vec4(a_data);
    vec2 a_extrude = data.xy - 128.0;
    vec2 pos_normal = vec2(a_pos_normal);
    vec2 tile_pos = floor(pos_normal * 0.5);
    // Along the row of the tile's color ramp that covers the clipped line.
    v_uv = vec2(a_progress.x, (a_progress.y + 0.5) / MLN_ELEM(drawableVector).ramp_height);

    // x is 1 if it's a round cap, 0 otherwise
    // y is 1 if the normal points up, and -1 if it points down
    // We store these in the least significant bit of a_pos_normal
    mediump vec2 normal = pos_normal - 2.0 * tile_pos;
    normal.y = normal.y * 2.0 - 1.0;
    v_normal = normal;
",
            translated_pos!(),
            r"
    float halfwidth = width / 2.0;

    float inset = gapwidth + (gapwidth > 0.0 ? ANTIALIASING : 0.0);
    float outset = gapwidth + halfwidth * (gapwidth > 0.0 ? 2.0 : 1.0) + (halfwidth == 0.0 ? 0.0 : ANTIALIASING);
",
            cull!(),
            r"
#ifdef ROW_BLUR
    v_blur = paint_float(props.blur, row, BLUR_IN_ROW, MLN_ELEM(drawableVector).blur_t);
#endif
#ifdef ROW_OPACITY
    v_opacity = opacity;
#endif

    // Scale the extrusion vector down to a normal and then up by the line width
    // of this vertex.
    mediump vec2 dist = outset * a_extrude * LINE_NORMAL_SCALE;

    // Offset the line to the side: along the miter vector of a join, which
    // every vertex of the join shares, and the vertex's normal elsewhere.
    mediump vec2 offset2 = offset * vec2(a_offset_normal) * LINE_NORMAL_SCALE * normal.y;

    mediump float ratio = MLN_ELEM(drawableVector).ratio;
#ifdef PROJECTION_GLOBE
    float adjustedThickness = projectLineThickness(pos.y);
    vec4 projected_no_extrude = projectTile(pos + offset2 / ratio * adjustedThickness);
    vec2 extrudedPos = pos + (offset2 + dist) / ratio * adjustedThickness;
    gl_Position = projectTile(extrudedPos);
    v_tile_x = antimeridianClipX(extrudedPos);
    vec4 projected_extrude = gl_Position - projected_no_extrude;
#else
    vec4 projected_extrude = MLN_ELEM(drawableVector).matrix * vec4(dist / ratio, 0.0, 0.0);
    gl_Position = applyLayerDepth(MLN_ELEM(drawableVector).matrix * vec4(pos + offset2 / ratio, 0.0, 1.0) + projected_extrude);
#endif

    // calculate how much the perspective view squishes or stretches the extrude
    float extrude_length_without_perspective = length(dist);
    float extrude_length_with_perspective = length(projected_extrude.xy / gl_Position.w * paintParams.units_to_pixels);
    v_gamma_scale = extrude_length_without_perspective / extrude_length_with_perspective;

    v_width2 = vec2(outset, inset);
}
",
        )
    };
}

const LINE_GRADIENT_FRAGMENT: &str = r"

MLN_LOC(0) in vec2 v_normal;
MLN_LOC(1) in vec2 v_width2;
MLN_LOC(2) in float v_gamma_scale;
MLN_LOC(3) in highp vec2 v_uv;

#ifdef ROW_BLUR
MLN_LOC(4) flat in lowp float v_blur;
#endif
#ifdef ROW_OPACITY
MLN_LOC(5) flat in lowp float v_opacity;
#endif

#ifdef PROJECTION_GLOBE
MLN_LOC(6) in highp float v_tile_x;
#endif

void main() {
#ifdef PROJECTION_GLOBE
    if (clippedAtAntimeridian(v_tile_x)) {
        discard;
    }
#endif

#ifdef ROW_BLUR
    lowp float blur = v_blur;
#else
    lowp float blur = props.blur;
#endif
#ifdef ROW_OPACITY
    lowp float opacity = v_opacity;
#else
    lowp float opacity = props.opacity;
#endif

    // Calculate the distance of the pixel from the line in pixels.
    float dist = length(v_normal) * v_width2.s;

    // Calculate the antialiasing fade factor. This is either when fading in
    // the line in case of an offset line (v_width2.t) or when fading out
    // (v_width2.s)
    float blur2 = (blur + 1.0 / paintParams.pixel_ratio) * v_gamma_scale;
    float alpha = clamp(min(dist - (v_width2.t - blur2), v_width2.s - dist) / blur2, 0.0, 1.0);

    vec4 color = texture(u_image, v_uv);

    fragColor = color * (alpha * opacity);
}
";

pub(crate) const LINE_GRADIENT: GlslSource =
    GlslSource { vertex: gradient_vertex!(texture), fragment: LINE_GRADIENT_FRAGMENT };

pub(crate) const LINE_GRADIENT_ES: GlslEsSource = LINE_GRADIENT.es(&LINE_GRADIENT_DECLARATIONS);

pub(crate) const LINE_GRADIENT_ROW_BUFFER: GlslSource =
    GlslSource { vertex: gradient_vertex!(buffer), fragment: LINE_GRADIENT_FRAGMENT };

/// The vertex stage of the pattern lines, which reads the rows as `$rows`
/// does.
macro_rules! pattern_vertex {
    ($rows:tt) => {
        concat!(
            line_constants!(),
            feature_rows!($rows),
            row_constants!(),
            r"

MLN_LOC(0) out vec2 v_normal;
MLN_LOC(1) out vec2 v_width2;
MLN_LOC(2) out float v_gamma_scale;
MLN_LOC(3) out float v_linesofar;

// The line's values that vary by feature in the draw: the same at each of
// its vertices. A pattern that varies by feature doesn't cross-fade, so it
// is both the one faded from and the one faded to.
#ifdef ROW_PATTERN
MLN_LOC(4) flat out highp vec4 v_pattern;
#endif
#ifdef ROW_BLUR
MLN_LOC(5) flat out lowp float v_blur;
#endif
#ifdef ROW_OPACITY
MLN_LOC(6) flat out lowp float v_opacity;
#endif
#ifdef ROW_WIDTH
MLN_LOC(7) flat out highp float v_floorwidth;
#endif

#ifdef PROJECTION_GLOBE
MLN_LOC(8) out highp float v_tile_x;
#endif

void main() {
",
            feature_row!(),
            r"
    mediump float gapwidth = paint_float(props.gapwidth, row, GAPWIDTH_IN_ROW,
                                         MLN_ELEM(drawableVector).gapwidth_t) / 2.0;
    lowp float offset = paint_float(props.offset, row, OFFSET_IN_ROW,
                                    MLN_ELEM(drawableVector).offset_t) * -1.0;
    mediump float width = paint_float(props.width, row, WIDTH_IN_ROW,
                                      MLN_ELEM(drawableVector).width_t);
    float opacity = paint_float(props.opacity, row, OPACITY_IN_ROW, MLN_ELEM(drawableVector).opacity_t);

    // the distance over which the line edge fades out.
    // Retina devices need a smaller distance to avoid aliasing.
    float ANTIALIASING = 1.0 / paintParams.pixel_ratio / 2.0;
    const float LINE_DISTANCE_SCALE = 2.0;

    vec4 data = vec4(a_data);
    vec2 a_extrude = data.xy - 128.0;
    vec2 pos_normal = vec2(a_pos_normal);
    vec2 tile_pos = floor(pos_normal * 0.5);

    // x is 1 if it's a round cap, 0 otherwise
    // y is 1 if the normal points up, and -1 if it points down
    // We store these in the least significant bit of a_pos_normal
    mediump vec2 normal = pos_normal - 2.0 * tile_pos;
    normal.y = normal.y * 2.0 - 1.0;
    v_normal = normal;
",
            translated_pos!(),
            r"
    float halfwidth = width / 2.0;

    float inset = gapwidth + (gapwidth > 0.0 ? ANTIALIASING : 0.0);
    float outset = gapwidth + halfwidth * (gapwidth > 0.0 ? 2.0 : 1.0) + (halfwidth == 0.0 ? 0.0 : ANTIALIASING);
",
            cull!(),
            r"
#ifdef ROW_PATTERN
    v_pattern = paint_quad(MLN_ELEM(drawableVector).pattern_from, row, PATTERN_IN_ROW);
#endif
#ifdef ROW_BLUR
    v_blur = paint_float(props.blur, row, BLUR_IN_ROW, MLN_ELEM(drawableVector).blur_t);
#endif
#ifdef ROW_OPACITY
    v_opacity = opacity;
#endif
#ifdef ROW_WIDTH
    // The floor width, from the width's values.
    v_floorwidth = paint_float(props.floorwidth, row, WIDTH_IN_ROW, MLN_ELEM(drawableVector).floorwidth_t);
#endif

    // Scale the extrusion vector down to a normal and then up by the line width
    // of this vertex.
    mediump vec2 dist = outset * a_extrude * LINE_NORMAL_SCALE;

    // Offset the line to the side: along the miter vector of a join, which
    // every vertex of the join shares, and the vertex's normal elsewhere.
    mediump vec2 offset2 = offset * vec2(a_offset_normal) * LINE_NORMAL_SCALE * normal.y;

    mediump float ratio = MLN_ELEM(drawableVector).ratio;
#ifdef PROJECTION_GLOBE
    float adjustedThickness = projectLineThickness(pos.y);
    vec4 projected_no_extrude = projectTile(pos + offset2 / ratio * adjustedThickness);
    vec2 extrudedPos = pos + (offset2 + dist) / ratio * adjustedThickness;
    gl_Position = projectTile(extrudedPos);
    v_tile_x = antimeridianClipX(extrudedPos);
    vec4 projected_extrude = gl_Position - projected_no_extrude;
#else
    vec4 projected_extrude = MLN_ELEM(drawableVector).matrix * vec4(dist / ratio, 0.0, 0.0);
    gl_Position = applyLayerDepth(MLN_ELEM(drawableVector).matrix * vec4(pos + offset2 / ratio, 0.0, 1.0) + projected_extrude);
#endif

    // calculate how much the perspective view squishes or stretches the extrude
    float extrude_length_without_perspective = length(dist);
    float extrude_length_with_perspective = length(projected_extrude.xy / gl_Position.w * paintParams.units_to_pixels);
    v_gamma_scale = extrude_length_without_perspective / extrude_length_with_perspective;

    v_width2 = vec2(outset, inset);
    v_linesofar = (floor(data.z / 4.0) + data.w * 64.0) * LINE_DISTANCE_SCALE;
}
",
        )
    };
}

const LINE_PATTERN_FRAGMENT: &str = r"#ifdef GL_ES
precision highp float;
#endif

MLN_LOC(0) in vec2 v_normal;
MLN_LOC(1) in vec2 v_width2;
MLN_LOC(2) in float v_gamma_scale;
MLN_LOC(3) in float v_linesofar;

#ifdef ROW_PATTERN
MLN_LOC(4) flat in highp vec4 v_pattern;
#endif
#ifdef ROW_BLUR
MLN_LOC(5) flat in lowp float v_blur;
#endif
#ifdef ROW_OPACITY
MLN_LOC(6) flat in lowp float v_opacity;
#endif
#ifdef ROW_WIDTH
MLN_LOC(7) flat in highp float v_floorwidth;
#endif

#ifdef PROJECTION_GLOBE
MLN_LOC(8) in highp float v_tile_x;
#endif

void main() {
#ifdef PROJECTION_GLOBE
    if (clippedAtAntimeridian(v_tile_x)) {
        discard;
    }
#endif

#ifdef ROW_BLUR
    lowp float blur = v_blur;
#else
    lowp float blur = props.blur;
#endif
#ifdef ROW_OPACITY
    lowp float opacity = v_opacity;
#else
    lowp float opacity = props.opacity;
#endif
#ifdef ROW_PATTERN
    highp vec4 pattern_from = v_pattern;
    highp vec4 pattern_to = v_pattern;
#else
    highp vec4 pattern_from = MLN_ELEM(tilePropsVector).pattern_from;
    highp vec4 pattern_to = MLN_ELEM(tilePropsVector).pattern_to;
#endif
#ifdef ROW_WIDTH
    float floorwidth = v_floorwidth;
#else
    float floorwidth = props.floorwidth;
#endif

    vec2 pattern_tl_a = pattern_from.xy;
    vec2 pattern_br_a = pattern_from.zw;
    vec2 pattern_tl_b = pattern_to.xy;
    vec2 pattern_br_b = pattern_to.zw;

    vec4 tile_scale = MLN_ELEM(tilePropsVector).scale;
    float pixelRatio = tile_scale.x;
    float tileZoomRatio = tile_scale.y;
    float fromScale = tile_scale.z;
    float toScale = tile_scale.w;

    vec2 display_size_a = vec2((pattern_br_a.x - pattern_tl_a.x) / pixelRatio, (pattern_br_a.y - pattern_tl_a.y) / pixelRatio);
    vec2 display_size_b = vec2((pattern_br_b.x - pattern_tl_b.x) / pixelRatio, (pattern_br_b.y - pattern_tl_b.y) / pixelRatio);

    vec2 pattern_size_a = vec2(display_size_a.x * fromScale / tileZoomRatio, display_size_a.y);
    vec2 pattern_size_b = vec2(display_size_b.x * toScale / tileZoomRatio, display_size_b.y);

    float aspect_a = display_size_a.y / floorwidth;
    float aspect_b = display_size_b.y / floorwidth;

    // Calculate the distance of the pixel from the line in pixels.
    float dist = length(v_normal) * v_width2.x;

    // Calculate the antialiasing fade factor. This is either when fading in
    // the line in case of an offset line (v_width2.y) or when fading out
    // (v_width2.x)
    float blur2 = (blur + 1.0 / paintParams.pixel_ratio) * v_gamma_scale;
    float alpha = clamp(min(dist - (v_width2.y - blur2), v_width2.x - dist) / blur2, 0.0, 1.0);

    float y = 0.5 * v_normal.y + 0.5;

    vec2 texel_size = 1.0 / MLN_ELEM(tilePropsVector).texsize;
    vec2 half_texel = 0.5 * texel_size;
    float fade = MLN_ELEM(tilePropsVector).fade;
    // A crossfade at 0 or 1 shows one pattern, so skip the other.
    vec4 color_a = vec4(0.0);
    if (fade < 1.0) {
        float x_a = mod(v_linesofar / pattern_size_a.x * aspect_a, 1.0);
        highp vec2 pos_a = atlas_pos((pattern_tl_a - 1.0) * texel_size, (pattern_br_a - pattern_tl_a + 2.0) * texel_size * vec2(x_a, y));
        pos_a = clamp(pos_a, (pattern_tl_a - 1.0) * texel_size + half_texel, (pattern_br_a + 1.0) * texel_size - half_texel);
        color_a = texture(u_image, pos_a);
    }
    vec4 color_b = vec4(0.0);
    if (fade > 0.0) {
        float x_b = mod(v_linesofar / pattern_size_b.x * aspect_b, 1.0);
        highp vec2 pos_b = atlas_pos((pattern_tl_b - 1.0) * texel_size, (pattern_br_b - pattern_tl_b + 2.0) * texel_size * vec2(x_b, y));
        pos_b = clamp(pos_b, (pattern_tl_b - 1.0) * texel_size + half_texel, (pattern_br_b + 1.0) * texel_size - half_texel);
        color_b = texture(u_image, pos_b);
    }

    vec4 color = mix(color_a, color_b, fade);

    fragColor = color * (alpha * opacity);
}
";

pub(crate) const LINE_PATTERN: GlslSource =
    GlslSource { vertex: pattern_vertex!(texture), fragment: LINE_PATTERN_FRAGMENT };

pub(crate) const LINE_PATTERN_ES: GlslEsSource = LINE_PATTERN.es(&LINE_PATTERN_DECLARATIONS);

pub(crate) const LINE_PATTERN_ROW_BUFFER: GlslSource =
    GlslSource { vertex: pattern_vertex!(buffer), fragment: LINE_PATTERN_FRAGMENT };

/// The vertex stage of the dashed lines, which reads the rows as `$rows`
/// does.
macro_rules! sdf_vertex {
    ($rows:tt) => {
        concat!(
            line_constants!(),
            feature_rows!($rows),
            row_constants!(),
            r"

MLN_LOC(0) out vec2 v_normal;
MLN_LOC(1) out vec2 v_width2;
MLN_LOC(2) out float v_gamma_scale;
MLN_LOC(3) out highp vec2 v_tex_a;
MLN_LOC(4) out highp vec2 v_tex_b;

// The line's values that vary by feature in the draw, and its dash length
// where its dash array does: the same at each of its vertices.
#ifdef ROW_COLOR
MLN_LOC(5) flat out highp vec4 v_color;
#endif
#ifdef ROW_BLUR
MLN_LOC(6) flat out lowp float v_blur;
#endif
#ifdef ROW_OPACITY
MLN_LOC(7) flat out lowp float v_opacity;
#endif
#ifdef ROW_FLOORWIDTH
MLN_LOC(8) flat out lowp float v_floorwidth;
#endif
#ifdef ROW_DASHARRAY
MLN_LOC(9) flat out highp float v_dash_width;
#endif

#ifdef PROJECTION_GLOBE
MLN_LOC(10) out highp float v_tile_x;
#endif

void main() {
",
            feature_row!(),
            r"
    lowp float floorwidth = paint_float(props.floorwidth, row, FLOORWIDTH_IN_ROW,
                                        MLN_ELEM(drawableVector).floorwidth_t);
    lowp float offset = paint_float(props.offset, row, OFFSET_IN_ROW,
                                    MLN_ELEM(drawableVector).offset_t) * -1.0;
    mediump float width = paint_float(props.width, row, WIDTH_IN_ROW,
                                      MLN_ELEM(drawableVector).width_t);
    mediump float gapwidth = paint_float(props.gapwidth, row, GAPWIDTH_IN_ROW,
                                         MLN_ELEM(drawableVector).gapwidth_t) / 2.0;
    float opacity = paint_float(props.opacity, row, OPACITY_IN_ROW, MLN_ELEM(drawableVector).opacity_t);

    // the distance over which the line edge fades out.
    // Retina devices need a smaller distance to avoid aliasing.
    float ANTIALIASING = 1.0 / paintParams.pixel_ratio / 2.0;
    const float LINE_DISTANCE_SCALE = 2.0;

    vec4 data = vec4(a_data);
    vec2 a_extrude = data.xy - 128.0;
    float linesofar = (floor(data.z / 4.0) + data.w * 64.0) * LINE_DISTANCE_SCALE;
    vec2 pos_normal = vec2(a_pos_normal);
    vec2 tile_pos = floor(pos_normal * 0.5);

    // x is 1 if it's a round cap, 0 otherwise
    // y is 1 if the normal points up, and -1 if it points down
    // We store these in the least significant bit of a_pos_normal
    mediump vec2 normal = pos_normal - 2.0 * tile_pos;
    normal.y = normal.y * 2.0 - 1.0;
    v_normal = normal;
",
            translated_pos!(),
            r"
    float halfwidth = width / 2.0;

    float inset = gapwidth + (gapwidth > 0.0 ? ANTIALIASING : 0.0);
    float outset = gapwidth + halfwidth * (gapwidth > 0.0 ? 2.0 : 1.0) + (halfwidth == 0.0 ? 0.0 : ANTIALIASING);
",
            cull!(),
            r"
#ifdef ROW_COLOR
    v_color = paint_color(props.color, row, COLOR_IN_ROW, MLN_ELEM(drawableVector).color_t);
#endif
#ifdef ROW_BLUR
    v_blur = paint_float(props.blur, row, BLUR_IN_ROW, MLN_ELEM(drawableVector).blur_t);
#endif
#ifdef ROW_OPACITY
    v_opacity = opacity;
#endif
#ifdef ROW_FLOORWIDTH
    v_floorwidth = floorwidth;
#endif

    // Scale the extrusion vector down to a normal and then up by the line width
    // of this vertex.
    mediump vec2 dist = outset * a_extrude * LINE_NORMAL_SCALE;

    // Offset the line to the side: along the miter vector of a join, which
    // every vertex of the join shares, and the vertex's normal elsewhere.
    mediump vec2 offset2 = offset * vec2(a_offset_normal) * LINE_NORMAL_SCALE * normal.y;

    mediump float ratio = MLN_ELEM(drawableVector).ratio;
#ifdef PROJECTION_GLOBE
    float adjustedThickness = projectLineThickness(pos.y);
    vec4 projected_no_extrude = projectTile(pos + offset2 / ratio * adjustedThickness);
    vec2 extrudedPos = pos + (offset2 + dist) / ratio * adjustedThickness;
    gl_Position = projectTile(extrudedPos);
    v_tile_x = antimeridianClipX(extrudedPos);
    vec4 projected_extrude = gl_Position - projected_no_extrude;
#else
    vec4 projected_extrude = MLN_ELEM(drawableVector).matrix * vec4(dist / ratio, 0.0, 0.0);
    gl_Position = applyLayerDepth(MLN_ELEM(drawableVector).matrix * vec4(pos + offset2 / ratio, 0.0, 1.0) + projected_extrude);
#endif

    // calculate how much the perspective view squishes or stretches the extrude
    float extrude_length_without_perspective = length(dist);
    float extrude_length_with_perspective = length(projected_extrude.xy / gl_Position.w * paintParams.units_to_pixels);
    v_gamma_scale = extrude_length_without_perspective / extrude_length_with_perspective;

    v_width2 = vec2(outset, inset);
",
            dash_patterns!(),
            r"
    v_tex_a = vec2(linesofar * patternscale_a.x / floorwidth, normal.y * patternscale_a.y + tex_y_a);
    v_tex_b = vec2(linesofar * patternscale_b.x / floorwidth, normal.y * patternscale_b.y + tex_y_b);
}
",
        )
    };
}

const LINE_SDF_FRAGMENT: &str = r"

MLN_LOC(0) in vec2 v_normal;
MLN_LOC(1) in vec2 v_width2;
MLN_LOC(2) in float v_gamma_scale;
MLN_LOC(3) in highp vec2 v_tex_a;
MLN_LOC(4) in highp vec2 v_tex_b;

#ifdef ROW_COLOR
MLN_LOC(5) flat in highp vec4 v_color;
#endif
#ifdef ROW_BLUR
MLN_LOC(6) flat in lowp float v_blur;
#endif
#ifdef ROW_OPACITY
MLN_LOC(7) flat in lowp float v_opacity;
#endif
#ifdef ROW_FLOORWIDTH
MLN_LOC(8) flat in lowp float v_floorwidth;
#endif
#ifdef ROW_DASHARRAY
MLN_LOC(9) flat in highp float v_dash_width;
#endif

#ifdef PROJECTION_GLOBE
MLN_LOC(10) in highp float v_tile_x;
#endif

void main() {
#ifdef PROJECTION_GLOBE
    if (clippedAtAntimeridian(v_tile_x)) {
        discard;
    }
#endif

#ifdef ROW_COLOR
    highp vec4 color = v_color;
#else
    highp vec4 color = props.color;
#endif
#ifdef ROW_BLUR
    lowp float blur = v_blur;
#else
    lowp float blur = props.blur;
#endif
#ifdef ROW_OPACITY
    lowp float opacity = v_opacity;
#else
    lowp float opacity = props.opacity;
#endif
#ifdef ROW_FLOORWIDTH
    lowp float floorwidth = v_floorwidth;
#else
    lowp float floorwidth = props.floorwidth;
#endif
#ifdef ROW_DASHARRAY
    highp float sdfgamma = MLN_ELEM(tilePropsVector).sdfgamma / v_dash_width;
#else
    highp float sdfgamma = MLN_ELEM(tilePropsVector).sdfgamma;
#endif

    // Calculate the distance of the pixel from the line in pixels.
    float dist = length(v_normal) * v_width2.x;

    // Calculate the antialiasing fade factor. This is either when fading in the
    // line in case of an offset line (`v_width2.y`) or when fading out (`v_width2.x`)
    float blur2 = (blur + 1.0 / paintParams.pixel_ratio) * v_gamma_scale;

    float sdfdist_a = texture(u_image, v_tex_a).a;
    float sdfdist_b = texture(u_image, v_tex_b).a;
    float sdfdist = mix(sdfdist_a, sdfdist_b, MLN_ELEM(tilePropsVector).mix);
    float alpha = clamp(min(dist - (v_width2.y - blur2), v_width2.x - dist) / blur2, 0.0, 1.0) *
                  smoothstep(0.5 - sdfgamma / floorwidth, 0.5 + sdfgamma / floorwidth, sdfdist);

    fragColor = color * (alpha * opacity);
}
";

pub(crate) const LINE_SDF: GlslSource = GlslSource { vertex: sdf_vertex!(texture), fragment: LINE_SDF_FRAGMENT };

pub(crate) const LINE_SDF_ES: GlslEsSource = LINE_SDF.es(&LINE_SDF_DECLARATIONS);

pub(crate) const LINE_SDF_ROW_BUFFER: GlslSource =
    GlslSource { vertex: sdf_vertex!(buffer), fragment: LINE_SDF_FRAGMENT };

/// The vertex stage of the dashed gradient lines, which reads the rows as
/// `$rows` does.
macro_rules! gradient_sdf_vertex {
    ($rows:tt) => {
        concat!(
            line_constants!(),
            feature_rows!($rows),
            row_constants!(),
            r"

MLN_LOC(0) out vec2 v_normal;
MLN_LOC(1) out vec2 v_width2;
MLN_LOC(2) out float v_gamma_scale;
MLN_LOC(3) out highp vec2 v_tex_a;
MLN_LOC(4) out highp vec2 v_tex_b;
MLN_LOC(5) out highp vec2 v_uv;

// The line's values that vary by feature in the draw, and its dash length
// where its dash array does: the same at each of its vertices.
#ifdef ROW_BLUR
MLN_LOC(6) flat out lowp float v_blur;
#endif
#ifdef ROW_OPACITY
MLN_LOC(7) flat out lowp float v_opacity;
#endif
#ifdef ROW_FLOORWIDTH
MLN_LOC(8) flat out lowp float v_floorwidth;
#endif
#ifdef ROW_DASHARRAY
MLN_LOC(9) flat out highp float v_dash_width;
#endif

#ifdef PROJECTION_GLOBE
MLN_LOC(10) out highp float v_tile_x;
#endif

void main() {
",
            feature_row!(),
            r"
    lowp float floorwidth = paint_float(props.floorwidth, row, FLOORWIDTH_IN_ROW,
                                        MLN_ELEM(drawableVector).floorwidth_t);
#ifdef PER_FEATURE
    mediump float offset = paint_float(props.offset, row, OFFSET_IN_ROW,
                                       MLN_ELEM(drawableVector).offset_t) * -1.0;
#else
    lowp float offset = props.offset * -1.0;
#endif
    mediump float width = paint_float(props.width, row, WIDTH_IN_ROW,
                                      MLN_ELEM(drawableVector).width_t);
    mediump float gapwidth = paint_float(props.gapwidth, row, GAPWIDTH_IN_ROW,
                                         MLN_ELEM(drawableVector).gapwidth_t) / 2.0;
    float opacity = paint_float(props.opacity, row, OPACITY_IN_ROW, MLN_ELEM(drawableVector).opacity_t);

    // the distance over which the line edge fades out.
    // Retina devices need a smaller distance to avoid aliasing.
    float ANTIALIASING = 1.0 / paintParams.pixel_ratio / 2.0;
    const float LINE_DISTANCE_SCALE = 2.0;

    vec4 data = vec4(a_data);
    vec2 a_extrude = data.xy - 128.0;
    float linesofar = (floor(data.z / 4.0) + data.w * 64.0) * LINE_DISTANCE_SCALE;
    // Along the row of the tile's color ramp that covers the clipped line.
    v_uv = vec2(a_progress.x, (a_progress.y + 0.5) / MLN_ELEM(drawableVector).ramp_height);
    vec2 pos_normal = vec2(a_pos_normal);
    vec2 tile_pos = floor(pos_normal * 0.5);

    // x is 1 if it's a round cap, 0 otherwise
    // y is 1 if the normal points up, and -1 if it points down
    // We store these in the least significant bit of a_pos_normal
    mediump vec2 normal = pos_normal - 2.0 * tile_pos;
    normal.y = normal.y * 2.0 - 1.0;
    v_normal = normal;
",
            translated_pos!(),
            r"
    float halfwidth = width / 2.0;

    float inset = gapwidth + (gapwidth > 0.0 ? ANTIALIASING : 0.0);
    float outset = gapwidth + halfwidth * (gapwidth > 0.0 ? 2.0 : 1.0) + (halfwidth == 0.0 ? 0.0 : ANTIALIASING);
",
            cull!(),
            r"
#ifdef ROW_BLUR
    v_blur = paint_float(props.blur, row, BLUR_IN_ROW, MLN_ELEM(drawableVector).blur_t);
#endif
#ifdef ROW_OPACITY
    v_opacity = opacity;
#endif
#ifdef ROW_FLOORWIDTH
    v_floorwidth = floorwidth;
#endif

    // Scale the extrusion vector down to a normal and then up by the line width
    // of this vertex.
    mediump vec2 dist = outset * a_extrude * LINE_NORMAL_SCALE;

    // Offset the line to the side: along the miter vector of a join, which
    // every vertex of the join shares, and the vertex's normal elsewhere.
    mediump vec2 offset2 = offset * vec2(a_offset_normal) * LINE_NORMAL_SCALE * normal.y;

    mediump float ratio = MLN_ELEM(drawableVector).ratio;
#ifdef PROJECTION_GLOBE
    float adjustedThickness = projectLineThickness(pos.y);
    vec4 projected_no_extrude = projectTile(pos + offset2 / ratio * adjustedThickness);
    vec2 extrudedPos = pos + (offset2 + dist) / ratio * adjustedThickness;
    gl_Position = projectTile(extrudedPos);
    v_tile_x = antimeridianClipX(extrudedPos);
    vec4 projected_extrude = gl_Position - projected_no_extrude;
#else
    vec4 projected_extrude = MLN_ELEM(drawableVector).matrix * vec4(dist / ratio, 0.0, 0.0);
    gl_Position = applyLayerDepth(MLN_ELEM(drawableVector).matrix * vec4(pos + offset2 / ratio, 0.0, 1.0) + projected_extrude);
#endif

    // calculate how much the perspective view squishes or stretches the extrude
    float extrude_length_without_perspective = length(dist);
    float extrude_length_with_perspective = length(projected_extrude.xy / gl_Position.w * paintParams.units_to_pixels);
    v_gamma_scale = extrude_length_without_perspective / extrude_length_with_perspective;

    v_width2 = vec2(outset, inset);
",
            dash_patterns!(),
            r"
    v_tex_a = vec2(linesofar * patternscale_a.x / floorwidth, normal.y * patternscale_a.y + tex_y_a);
    v_tex_b = vec2(linesofar * patternscale_b.x / floorwidth, normal.y * patternscale_b.y + tex_y_b);
}
",
        )
    };
}

const LINE_GRADIENT_SDF_FRAGMENT: &str = r"

MLN_LOC(0) in vec2 v_normal;
MLN_LOC(1) in vec2 v_width2;
MLN_LOC(2) in float v_gamma_scale;
MLN_LOC(3) in highp vec2 v_tex_a;
MLN_LOC(4) in highp vec2 v_tex_b;
MLN_LOC(5) in highp vec2 v_uv;

#ifdef ROW_BLUR
MLN_LOC(6) flat in lowp float v_blur;
#endif
#ifdef ROW_OPACITY
MLN_LOC(7) flat in lowp float v_opacity;
#endif
#ifdef ROW_FLOORWIDTH
MLN_LOC(8) flat in lowp float v_floorwidth;
#endif
#ifdef ROW_DASHARRAY
MLN_LOC(9) flat in highp float v_dash_width;
#endif

#ifdef PROJECTION_GLOBE
MLN_LOC(10) in highp float v_tile_x;
#endif

void main() {
#ifdef PROJECTION_GLOBE
    if (clippedAtAntimeridian(v_tile_x)) {
        discard;
    }
#endif

#ifdef ROW_BLUR
    lowp float blur = v_blur;
#else
    lowp float blur = props.blur;
#endif
#ifdef ROW_OPACITY
    lowp float opacity = v_opacity;
#else
    lowp float opacity = props.opacity;
#endif
#ifdef ROW_FLOORWIDTH
    lowp float floorwidth = v_floorwidth;
#else
    lowp float floorwidth = props.floorwidth;
#endif
#ifdef ROW_DASHARRAY
    highp float sdfgamma = MLN_ELEM(tilePropsVector).sdfgamma / v_dash_width;
#else
    highp float sdfgamma = MLN_ELEM(tilePropsVector).sdfgamma;
#endif

    // Calculate the distance of the pixel from the line in pixels.
    float dist = length(v_normal) * v_width2.x;

    // Calculate the antialiasing fade factor. This is either when fading in the
    // line in case of an offset line (`v_width2.y`) or when fading out (`v_width2.x`)
    float blur2 = (blur + 1.0 / paintParams.pixel_ratio) * v_gamma_scale;

    float sdfdist_a = texture(u_image_dash, v_tex_a).a;
    float sdfdist_b = texture(u_image_dash, v_tex_b).a;
    float sdfdist = mix(sdfdist_a, sdfdist_b, MLN_ELEM(tilePropsVector).mix);
    float alpha = clamp(min(dist - (v_width2.y - blur2), v_width2.x - dist) / blur2, 0.0, 1.0) *
                  smoothstep(0.5 - sdfgamma / floorwidth, 0.5 + sdfgamma / floorwidth, sdfdist);

    vec4 color = texture(u_image, v_uv);

    fragColor = color * (alpha * opacity);
}
";

pub(crate) const LINE_GRADIENT_SDF: GlslSource =
    GlslSource { vertex: gradient_sdf_vertex!(texture), fragment: LINE_GRADIENT_SDF_FRAGMENT };

pub(crate) const LINE_GRADIENT_SDF_ES: GlslEsSource = LINE_GRADIENT_SDF.es(&LINE_SDF_DECLARATIONS);

pub(crate) const LINE_GRADIENT_SDF_ROW_BUFFER: GlslSource =
    GlslSource { vertex: gradient_sdf_vertex!(buffer), fragment: LINE_GRADIENT_SDF_FRAGMENT };
