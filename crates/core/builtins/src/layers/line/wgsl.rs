//! The WGSL of the lines' programs.

use mln_engine::draw::rows::wgsl::feature_rows;
use mln_gfx::shaders::source::WgslSource;

/// The line programs' `LINE_NORMAL_SCALE`.
macro_rules! line_constants {
    () => {
        r"
const LINE_NORMAL_SCALE: f32 = 1.0 / 63.0;  // 1.0 / (127 / 2)
"
    };
}

/// The row's layout, which a draw bakes into its pipeline: how many quads a
/// row has, and where each property's values are in it (`ROW_<NAME>`), or
/// `NOT_IN_ROW` where the property takes the layer's value. A draw's key
/// sets those of its layout (`layer::line_rows`), and has the define
/// `ROW_<NAME>` only for them, which the stages test to tell whether the
/// property varies by feature in the draw.
macro_rules! row_constants {
    () => {
        r"
override ROW_QUADS: u32 = 1u;
override ROW_COLOR: u32 = 0xffffffffu;
override ROW_BLUR: u32 = 0xffffffffu;
override ROW_OPACITY: u32 = 0xffffffffu;
override ROW_GAPWIDTH: u32 = 0xffffffffu;
override ROW_OFFSET: u32 = 0xffffffffu;
override ROW_WIDTH: u32 = 0xffffffffu;
override ROW_FLOORWIDTH: u32 = 0xffffffffu;
override ROW_PATTERN: u32 = 0xffffffffu;
override ROW_DASHARRAY: u32 = 0xffffffffu;
override ROW_TRANSLATE: u32 = 0xffffffffu;
"
    };
}

/// The row of the vertex's feature, `row`, in a variant that reads rows,
/// and 0, which the paint functions ignore, in one that doesn't. A table's
/// row number is in the high half of `in.feature`, which also holds the
/// vertex's offset direction, unless the vertex has a stream of its own for
/// it (`FEATURE_STREAM`).
/// `feature_row!(inline)`, in a program whose block has an inline row,
/// reads that row instead in a variant that has one (`ROW_INLINE`).
macro_rules! feature_row {
    () => {
        r"
#ifdef FEATURE_STREAM
    let row = load_row(in.feature, ROW_QUADS);
#else
#ifdef FEATURE_ROWS
    let row = load_row(in.feature >> 16u, ROW_QUADS);
#else
    let row = 0u;
#endif
#endif
"
    };
    (inline) => {
        concat!(
            r"
#ifdef ROW_INLINE
    let row = Row(0u, drawable.inline_row[0], drawable.inline_row[1]);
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
    let translate = paint_quad(vec4<f32>(0.0), row, ROW_TRANSLATE);
    let translate_matrix = projectionVector[globalIndex.value].translate_matrix;
    let pos = tile_pos + mat2x2<f32>(translate_matrix.xy, translate_matrix.zw) *
                         mix(translate.xy, translate.zw, drawable.translate_t);
#else
    let pos = tile_pos;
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
        out.position = vec4<f32>(2.0, 2.0, 2.0, 1.0);
        return out;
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
    var patternscale_a = drawable.patternscale_a;
    var patternscale_b = drawable.patternscale_b;
    var tex_y_a = drawable.tex_y_a;
    var tex_y_b = drawable.tex_y_b;
#ifdef ROW_DASHARRAY
    let dash = row_quad(row, ROW_DASHARRAY);
    patternscale_a = vec2<f32>(drawable.patternscale_a.x / dash.z, -dash.y / 2.0 / drawable.atlas_height);
    patternscale_b = vec2<f32>(drawable.patternscale_b.x / dash.z, patternscale_a.y);
    tex_y_a = (dash.x + 0.5) / drawable.atlas_height;
    tex_y_b = tex_y_a;
    out.v_dash_width = dash.z;
#endif
"
    };
}

/// The vertex stage of the dashed gradient lines, which reads the rows as
/// `$rows` does.
macro_rules! gradient_sdf_vertex {
    ($rows:tt) => {
        concat!(
            line_constants!(),
            feature_rows!($rows),
            row_constants!(),
            r"

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) v_width2: vec2<f32>,
    @location(1) v_normal: vec2<f32>,
    @location(2) v_gamma_scale: f32,
    @location(3) v_tex_a: vec2<f32>,
    @location(4) v_tex_b: vec2<f32>,
    @location(5) v_uv: vec2<f32>,
    // The line's values that vary by feature in the draw, and its dash
    // length where its dash array does: the same at each of its vertices.
#ifdef ROW_BLUR
    @location(6) @interpolate(flat) v_blur: f32,
#endif
#ifdef ROW_OPACITY
    @location(7) @interpolate(flat) v_opacity: f32,
#endif
#ifdef ROW_FLOORWIDTH
    @location(8) @interpolate(flat) v_floorwidth: f32,
#endif
#ifdef ROW_DASHARRAY
    @location(9) @interpolate(flat) v_dash_width: f32,
#endif
#ifdef PROJECTION_GLOBE
    @location(10) v_tile_x: f32,
#else
#ifdef TILE_CLIP
    @location(10) v_tile_clip: vec4<f32>,
#endif
#endif
};

@vertex
fn main(in: VertexInput) -> VertexOutput {
    var out: VertexOutput;
    let index = globalIndex.value;
    let drawable = drawableVector[index];
",
            feature_row!(),
            r"
    // Constants
    let LINE_DISTANCE_SCALE = 2.0;

    // Unpack vertex data
    let a_extrude = vec2<f32>(f32(in.data.x), f32(in.data.y)) - 128.0;
    let v_linesofar = (floor(f32(in.data.z) * 0.25) + f32(in.data.w) * 64.0) * LINE_DISTANCE_SCALE;
    // Along the row of the tile's color ramp that covers the clipped line.
    let v_uv = vec2<f32>(in.progress.x, (in.progress.y + 0.5) / drawable.ramp_height);

    // Unpack position and normal
    let tile_pos = floor(vec2<f32>(f32(in.pos_normal.x), f32(in.pos_normal.y)) * 0.5);
    let normal = vec2<f32>(f32(in.pos_normal.x), f32(in.pos_normal.y)) - 2.0 * tile_pos;
    let v_normal = vec2<f32>(normal.x, normal.y * 2.0 - 1.0);
",
            translated_pos!(),
            r"
    let gapwidth = paint_float(props.gapwidth, row, ROW_GAPWIDTH, drawable.gapwidth_t) / 2.0;
    let offset = -paint_float(props.offset, row, ROW_OFFSET, drawable.offset_t);
    let width = paint_float(props.width, row, ROW_WIDTH, drawable.width_t);
    let opacity = paint_float(props.opacity, row, ROW_OPACITY, drawable.opacity_t);
    let floorwidth = paint_float(props.floorwidth, row, ROW_FLOORWIDTH, drawable.floorwidth_t);

    let pixel_ratio = max(paintParams.pixel_ratio, 1e-6);
    let antialiasing = 0.5 / pixel_ratio;

    let halfwidth = width / 2.0;
    let inset = gapwidth + select(0.0, antialiasing, gapwidth > 0.0);
    let outset = gapwidth + halfwidth * select(1.0, 2.0, gapwidth > 0.0) +
                 select(0.0, antialiasing, halfwidth != 0.0);
",
            cull!(),
            r"
#ifdef ROW_BLUR
    out.v_blur = paint_float(props.blur, row, ROW_BLUR, drawable.blur_t);
#endif
#ifdef ROW_OPACITY
    out.v_opacity = opacity;
#endif
#ifdef ROW_FLOORWIDTH
    out.v_floorwidth = floorwidth;
#endif

    // Scale the extrusion vector
    let dist = outset * a_extrude * LINE_NORMAL_SCALE;

    // Offset the line to the side: along the miter vector of a join, which
    // every vertex of the join shares, and the vertex's normal elsewhere.
    let offset2 = offset * vec2<f32>(in.offset_normal) * LINE_NORMAL_SCALE * v_normal.y;

#ifdef PROJECTION_GLOBE
    let adjustedThickness = projectLineThickness(pos.y, projectionVector[globalIndex.value]);
    let projected_no_extrude = projectTile(pos + offset2 / drawable.ratio * adjustedThickness, projectionVector[globalIndex.value]);
    let extrudedPos = pos + (offset2 + dist) / drawable.ratio * adjustedThickness;
    let position_globe = projectTile(extrudedPos, projectionVector[globalIndex.value]);
    out.v_tile_x = antimeridianClipX(extrudedPos, projectionVector[globalIndex.value]);
    let projected_extrude = position_globe - projected_no_extrude;
    let position = position_globe;
#else
    let projected_extrude = drawable.matrix * vec4<f32>(dist / drawable.ratio, 0.0, 0.0);
    let projected_offset = drawable.matrix * vec4<f32>(offset2 / drawable.ratio, 0.0, 0.0);
    let position = applyLayerDepth(drawable.matrix * vec4<f32>(pos, 0.0, 1.0) + projected_offset + projected_extrude, projectionVector[globalIndex.value]);
#ifdef TILE_CLIP
    let d = (offset2 + dist) / drawable.ratio + projectionVector[globalIndex.value].translate;
    out.v_tile_clip = vec4<f32>(pos.x + d.x, (8192.0 - pos.x) - d.x, pos.y + d.y, (8192.0 - pos.y) - d.y);
#endif
#endif

    // Calculate gamma scale
    let extrude_length_without_perspective = length(dist);
    let extrude_length_with_perspective = length(projected_extrude.xy / position.w * paintParams.units_to_pixels);

    // Calculate texture coordinates
",
            dash_patterns!(),
            r"
    let tex_a = vec2<f32>(
        v_linesofar * patternscale_a.x / floorwidth,
        v_normal.y * patternscale_a.y + tex_y_a
    );
    let tex_b = vec2<f32>(
        v_linesofar * patternscale_b.x / floorwidth,
        v_normal.y * patternscale_b.y + tex_y_b
    );

    out.position = position;
    out.v_width2 = vec2<f32>(outset, inset);
    out.v_normal = v_normal;
    out.v_gamma_scale = extrude_length_without_perspective / extrude_length_with_perspective;
    out.v_tex_a = tex_a;
    out.v_tex_b = tex_b;
    out.v_uv = v_uv;

    return out;
}
",
        )
    };
}

const LINE_GRADIENT_SDF_FRAGMENT: &str = r"

struct FragmentInput {
    @location(0) v_width2: vec2<f32>,
    @location(1) v_normal: vec2<f32>,
    @location(2) v_gamma_scale: f32,
    @location(3) v_tex_a: vec2<f32>,
    @location(4) v_tex_b: vec2<f32>,
    @location(5) v_uv: vec2<f32>,
#ifdef ROW_BLUR
    @location(6) @interpolate(flat) v_blur: f32,
#endif
#ifdef ROW_OPACITY
    @location(7) @interpolate(flat) v_opacity: f32,
#endif
#ifdef ROW_FLOORWIDTH
    @location(8) @interpolate(flat) v_floorwidth: f32,
#endif
#ifdef ROW_DASHARRAY
    @location(9) @interpolate(flat) v_dash_width: f32,
#endif
#ifdef PROJECTION_GLOBE
    @location(10) v_tile_x: f32,
#else
#ifdef TILE_CLIP
    @location(10) v_tile_clip: vec4<f32>,
#endif
#endif
};

@fragment
fn main(in: FragmentInput) -> @location(0) vec4<f32> {
#ifdef PROJECTION_GLOBE
    if (clippedAtAntimeridian(in.v_tile_x)) {
        discard;
    }
#endif
    let tileProps = tilePropsVector[globalIndex.value];
#ifdef ROW_BLUR
    let blur = in.v_blur;
#else
    let blur = props.blur;
#endif
#ifdef ROW_OPACITY
    let opacity = in.v_opacity;
#else
    let opacity = props.opacity;
#endif
#ifdef ROW_FLOORWIDTH
    let floorwidth = in.v_floorwidth;
#else
    let floorwidth = props.floorwidth;
#endif
#ifdef ROW_DASHARRAY
    let sdfgamma = tileProps.sdfgamma / in.v_dash_width;
#else
    let sdfgamma = tileProps.sdfgamma;
#endif

    // Calculate the distance of the pixel from the line
    let dist = length(in.v_normal) * in.v_width2.x;

    // Calculate the antialiasing fade factor
    let pixel_ratio = max(paintParams.pixel_ratio, 1e-6);
    let blur2 = (blur + 1.0 / pixel_ratio) * in.v_gamma_scale;
    let alpha = clamp(min(dist - (in.v_width2.y - blur2), in.v_width2.x - dist) / blur2, 0.0, 1.0);

    // Sample SDF texture
    let dist_a = textureSample(image_dash, image_dash_sampler, in.v_tex_a).r;
    let dist_b = textureSample(image_dash, image_dash_sampler, in.v_tex_b).r;
    let sdfdist = mix(dist_a, dist_b, tileProps.mix);

    // Calculate SDF alpha
    let sdf_alpha = smoothstep(0.5 - sdfgamma / floorwidth, 0.5 + sdfgamma / floorwidth, sdfdist);

    let color = textureSample(image, image_sampler, in.v_uv);

#ifndef PROJECTION_GLOBE
#ifdef TILE_CLIP
    // Shift the half-open tile box [0, 8192) by 0.01 px via fwidth so pixel
    // centers on a tile seam land on the right/bottom tile rather than both
    // tiles discarding on f32 interpolation noise.
    let tile_clip_eps = fwidth(in.v_tile_clip) * 0.01;
    if (in.v_tile_clip.x < -tile_clip_eps.x || in.v_tile_clip.y <= tile_clip_eps.y
        || in.v_tile_clip.z < -tile_clip_eps.z || in.v_tile_clip.w <= tile_clip_eps.w) {
        discard;
    }
#endif
#endif
    return color * (alpha * opacity * sdf_alpha);
}
";

pub(crate) const LINE_GRADIENT_SDF: WgslSource = WgslSource {
    vertex: Some(gradient_sdf_vertex!(texture)),
    fragment: Some(LINE_GRADIENT_SDF_FRAGMENT),
    prelude: None,
};

pub(crate) const LINE_GRADIENT_SDF_ROW_BUFFER: WgslSource = WgslSource {
    vertex: Some(gradient_sdf_vertex!(buffer)),
    fragment: Some(LINE_GRADIENT_SDF_FRAGMENT),
    prelude: None,
};

/// The vertex stage of the gradient lines, which reads the rows as `$rows`
/// does.
macro_rules! gradient_vertex {
    ($rows:tt) => {
        concat!(
            line_constants!(),
            feature_rows!($rows),
            row_constants!(),
            r"

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) v_width2: vec2<f32>,
    @location(1) v_normal: vec2<f32>,
    @location(2) v_gamma_scale: f32,
    @location(3) v_uv: vec2<f32>,
    // The line's values that vary by feature in the draw: the same at each
    // of its vertices.
#ifdef ROW_BLUR
    @location(4) @interpolate(flat) v_blur: f32,
#endif
#ifdef ROW_OPACITY
    @location(5) @interpolate(flat) v_opacity: f32,
#endif
#ifdef PROJECTION_GLOBE
    @location(6) v_tile_x: f32,
#else
#ifdef TILE_CLIP
    @location(6) v_tile_clip: vec4<f32>,
#endif
#endif
};

@vertex
fn main(in: VertexInput) -> VertexOutput {
    var out: VertexOutput;
    let drawable = drawableVector[globalIndex.value];
",
            feature_row!(inline),
            r"
    // Constants
    let pixel_ratio = max(paintParams.pixel_ratio, 1e-6);
    let antialiasing = 0.5 / pixel_ratio;

    // Unpack vertex data
    let a_extrude = vec2<f32>(f32(in.data.x), f32(in.data.y)) - 128.0;
    // Along the row of the tile's color ramp that covers the clipped line.
    let v_uv = vec2<f32>(in.progress.x, (in.progress.y + 0.5) / drawable.ramp_height);

    // Unpack position and normal
    let tile_pos = floor(vec2<f32>(f32(in.pos_normal.x), f32(in.pos_normal.y)) * 0.5);
    let normal = vec2<f32>(f32(in.pos_normal.x), f32(in.pos_normal.y)) - 2.0 * tile_pos;
    let v_normal = vec2<f32>(normal.x, normal.y * 2.0 - 1.0);
",
            translated_pos!(),
            r"
    let gapwidth = paint_float(props.gapwidth, row, ROW_GAPWIDTH, drawable.gapwidth_t) / 2.0;
    let offset = -paint_float(props.offset, row, ROW_OFFSET, drawable.offset_t);
    let width = paint_float(props.width, row, ROW_WIDTH, drawable.width_t);
    let opacity = paint_float(props.opacity, row, ROW_OPACITY, drawable.opacity_t);

    let halfwidth = width / 2.0;
    let inset = gapwidth + select(0.0, antialiasing, gapwidth > 0.0);
    let outset = gapwidth + halfwidth * select(1.0, 2.0, gapwidth > 0.0) +
                 select(0.0, antialiasing, halfwidth != 0.0);
",
            cull!(),
            r"
#ifdef ROW_BLUR
    out.v_blur = paint_float(props.blur, row, ROW_BLUR, drawable.blur_t);
#endif
#ifdef ROW_OPACITY
    out.v_opacity = opacity;
#endif

    // Scale the extrusion vector down to a normal and then up by the line width
    let dist = outset * a_extrude * LINE_NORMAL_SCALE;

    // Offset the line to the side: along the miter vector of a join, which
    // every vertex of the join shares, and the vertex's normal elsewhere.
    let offset2 = offset * vec2<f32>(in.offset_normal) * LINE_NORMAL_SCALE * v_normal.y;

#ifdef PROJECTION_GLOBE
    let adjustedThickness = projectLineThickness(pos.y, projectionVector[globalIndex.value]);
    let projected_no_extrude = projectTile(pos + offset2 / drawable.ratio * adjustedThickness, projectionVector[globalIndex.value]);
    let extrudedPos = pos + (offset2 + dist) / drawable.ratio * adjustedThickness;
    let position_globe = projectTile(extrudedPos, projectionVector[globalIndex.value]);
    out.v_tile_x = antimeridianClipX(extrudedPos, projectionVector[globalIndex.value]);
    let projected_extrude = position_globe - projected_no_extrude;
    let position = position_globe;
#else
    let projected_extrude = drawable.matrix * vec4<f32>(dist / drawable.ratio, 0.0, 0.0);
    let projected_offset = drawable.matrix * vec4<f32>(offset2 / drawable.ratio, 0.0, 0.0);
    let position = applyLayerDepth(drawable.matrix * vec4<f32>(pos, 0.0, 1.0) + projected_offset + projected_extrude, projectionVector[globalIndex.value]);
#ifdef TILE_CLIP
    let d = (offset2 + dist) / drawable.ratio + projectionVector[globalIndex.value].translate;
    out.v_tile_clip = vec4<f32>(pos.x + d.x, (8192.0 - pos.x) - d.x, pos.y + d.y, (8192.0 - pos.y) - d.y);
#endif
#endif

    // Calculate gamma scale
    let extrude_length_without_perspective = length(dist);
    let extrude_length_with_perspective = length(projected_extrude.xy / position.w * paintParams.units_to_pixels);

    out.position = position;
    out.v_width2 = vec2<f32>(outset, inset);
    out.v_normal = v_normal;
    out.v_gamma_scale = extrude_length_without_perspective / extrude_length_with_perspective;
    out.v_uv = v_uv;

    return out;
}
",
        )
    };
}

const LINE_GRADIENT_FRAGMENT: &str = r"

struct FragmentInput {
    @location(0) v_width2: vec2<f32>,
    @location(1) v_normal: vec2<f32>,
    @location(2) v_gamma_scale: f32,
    @location(3) v_uv: vec2<f32>,
#ifdef ROW_BLUR
    @location(4) @interpolate(flat) v_blur: f32,
#endif
#ifdef ROW_OPACITY
    @location(5) @interpolate(flat) v_opacity: f32,
#endif
#ifdef PROJECTION_GLOBE
    @location(6) v_tile_x: f32,
#else
#ifdef TILE_CLIP
    @location(6) v_tile_clip: vec4<f32>,
#endif
#endif
};

@fragment
fn main(in: FragmentInput) -> @location(0) vec4<f32> {
#ifdef PROJECTION_GLOBE
    if (clippedAtAntimeridian(in.v_tile_x)) {
        discard;
    }
#endif
#ifdef ROW_BLUR
    let blur = in.v_blur;
#else
    let blur = props.blur;
#endif
#ifdef ROW_OPACITY
    let opacity = in.v_opacity;
#else
    let opacity = props.opacity;
#endif

    // Calculate the distance of the pixel from the line
    let dist = length(in.v_normal) * in.v_width2.x;

    // Calculate the antialiasing fade factor
    let pixel_ratio = max(paintParams.pixel_ratio, 1e-6);
    let blur2 = (blur + 1.0 / pixel_ratio) * in.v_gamma_scale;
    let alpha = clamp(min(dist - (in.v_width2.y - blur2), in.v_width2.x - dist) / blur2, 0.0, 1.0);

    let color = textureSample(image, image_sampler, in.v_uv);

#ifndef PROJECTION_GLOBE
#ifdef TILE_CLIP
    // Shift the half-open tile box [0, 8192) by 0.01 px via fwidth so pixel
    // centers on a tile seam land on the right/bottom tile rather than both
    // tiles discarding on f32 interpolation noise.
    let tile_clip_eps = fwidth(in.v_tile_clip) * 0.01;
    if (in.v_tile_clip.x < -tile_clip_eps.x || in.v_tile_clip.y <= tile_clip_eps.y
        || in.v_tile_clip.z < -tile_clip_eps.z || in.v_tile_clip.w <= tile_clip_eps.w) {
        discard;
    }
#endif
#endif
    return color * (alpha * opacity);
}
";

pub(crate) const LINE_GRADIENT: WgslSource =
    WgslSource { vertex: Some(gradient_vertex!(texture)), fragment: Some(LINE_GRADIENT_FRAGMENT), prelude: None };

pub(crate) const LINE_GRADIENT_ROW_BUFFER: WgslSource =
    WgslSource { vertex: Some(gradient_vertex!(buffer)), fragment: Some(LINE_GRADIENT_FRAGMENT), prelude: None };

/// The vertex stage of the pattern lines, which reads the rows as `$rows`
/// does.
macro_rules! pattern_vertex {
    ($rows:tt) => {
        concat!(
            line_constants!(),
            feature_rows!($rows),
            row_constants!(),
            r"

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) v_width2: vec2<f32>,
    @location(1) v_normal: vec2<f32>,
    @location(2) v_gamma_scale: f32,
    @location(3) v_linesofar: f32,
    // The line's values that vary by feature in the draw: the same at each
    // of its vertices. A pattern that varies by feature doesn't cross-fade,
    // so it is both the one faded from and the one faded to.
#ifdef ROW_PATTERN
    @location(4) @interpolate(flat) v_pattern: vec4<f32>,
#endif
#ifdef ROW_BLUR
    @location(5) @interpolate(flat) v_blur: f32,
#endif
#ifdef ROW_OPACITY
    @location(6) @interpolate(flat) v_opacity: f32,
#endif
#ifdef ROW_WIDTH
    @location(7) @interpolate(flat) v_floorwidth: f32,
#endif
#ifdef PROJECTION_GLOBE
    @location(8) v_tile_x: f32,
#else
#ifdef TILE_CLIP
    @location(8) v_tile_clip: vec4<f32>,
#endif
#endif
};

@vertex
fn main(in: VertexInput) -> VertexOutput {
    var out: VertexOutput;
    let index = globalIndex.value;
    let drawable = drawableVector[index];
",
            feature_row!(),
            r"
    let ratio = max(drawable.ratio, 1e-6);
    let antialiasing = 0.5 / paintParams.pixel_ratio;
    let lineDistanceScale = 2.0;

    let a_extrude = vec2<f32>(f32(in.data.x), f32(in.data.y)) - 128.0;
    let v_linesofar = (floor(f32(in.data.z) * 0.25) + f32(in.data.w) * 64.0) * lineDistanceScale;

    let raw_pos = vec2<f32>(f32(in.pos_normal.x), f32(in.pos_normal.y));
    let tile_pos = floor(raw_pos * 0.5);
    let normal = raw_pos - 2.0 * tile_pos;
    let v_normal = vec2<f32>(normal.x, normal.y * 2.0 - 1.0);
",
            translated_pos!(),
            r"
    let gapwidth = paint_float(props.gapwidth, row, ROW_GAPWIDTH, drawable.gapwidth_t) * 0.5;
    let offset = -paint_float(props.offset, row, ROW_OFFSET, drawable.offset_t);
    let width = paint_float(props.width, row, ROW_WIDTH, drawable.width_t);
    let opacity = paint_float(props.opacity, row, ROW_OPACITY, drawable.opacity_t);

    let halfwidth = width * 0.5;
    let inset = gapwidth + select(0.0, antialiasing, gapwidth > 0.0);
    let outset = gapwidth + halfwidth * select(1.0, 2.0, gapwidth > 0.0) + select(0.0, antialiasing, halfwidth != 0.0);
",
            cull!(),
            r"
#ifdef ROW_PATTERN
    out.v_pattern = paint_quad(drawable.pattern_from, row, ROW_PATTERN);
#endif
#ifdef ROW_BLUR
    out.v_blur = paint_float(props.blur, row, ROW_BLUR, drawable.blur_t);
#endif
#ifdef ROW_OPACITY
    out.v_opacity = opacity;
#endif
#ifdef ROW_WIDTH
    // The floor width, from the width's values.
    out.v_floorwidth = paint_float(props.floorwidth, row, ROW_WIDTH, drawable.floorwidth_t);
#endif

    let dist = outset * a_extrude * LINE_NORMAL_SCALE;

    // Offset the line to the side: along the miter vector of a join, which
    // every vertex of the join shares, and the vertex's normal elsewhere.
    let offset2 = offset * vec2<f32>(in.offset_normal) * LINE_NORMAL_SCALE * v_normal.y;

#ifdef PROJECTION_GLOBE
    let adjustedThickness = projectLineThickness(pos.y, projectionVector[globalIndex.value]);
    let projected_no_extrude = projectTile(pos + offset2 / ratio * adjustedThickness, projectionVector[globalIndex.value]);
    let extrudedPos = pos + (offset2 + dist) / ratio * adjustedThickness;
    let position_globe = projectTile(extrudedPos, projectionVector[globalIndex.value]);
    out.v_tile_x = antimeridianClipX(extrudedPos, projectionVector[globalIndex.value]);
    let projected_extrude = position_globe - projected_no_extrude;
    let position = position_globe;
#else
    let projected_extrude = drawable.matrix * vec4<f32>(dist / ratio, 0.0, 0.0);
    let projected_offset = drawable.matrix * vec4<f32>(offset2 / ratio, 0.0, 0.0);
    let position = applyLayerDepth(drawable.matrix * vec4<f32>(pos, 0.0, 1.0) + projected_offset + projected_extrude, projectionVector[globalIndex.value]);
#ifdef TILE_CLIP
    let d = (offset2 + dist) / ratio + projectionVector[globalIndex.value].translate;
    out.v_tile_clip = vec4<f32>(pos.x + d.x, (8192.0 - pos.x) - d.x, pos.y + d.y, (8192.0 - pos.y) - d.y);
#endif
#endif

    let extrude_length_without_perspective = length(dist);
    let extrude_length_with_perspective = length(projected_extrude.xy / position.w * paintParams.units_to_pixels);
    let gamma_scale = extrude_length_without_perspective / max(extrude_length_with_perspective, 1e-6);

    out.position = position;
    out.v_width2 = vec2<f32>(outset, inset);
    out.v_normal = v_normal;
    out.v_gamma_scale = gamma_scale;
    out.v_linesofar = v_linesofar;

    return out;
}
",
        )
    };
}

const LINE_PATTERN_FRAGMENT: &str = r"

struct FragmentInput {
    @location(0) v_width2: vec2<f32>,
    @location(1) v_normal: vec2<f32>,
    @location(2) v_gamma_scale: f32,
    @location(3) v_linesofar: f32,
#ifdef ROW_PATTERN
    @location(4) @interpolate(flat) v_pattern: vec4<f32>,
#endif
#ifdef ROW_BLUR
    @location(5) @interpolate(flat) v_blur: f32,
#endif
#ifdef ROW_OPACITY
    @location(6) @interpolate(flat) v_opacity: f32,
#endif
#ifdef ROW_WIDTH
    @location(7) @interpolate(flat) v_floorwidth: f32,
#endif
#ifdef PROJECTION_GLOBE
    @location(8) v_tile_x: f32,
#else
#ifdef TILE_CLIP
    @location(8) v_tile_clip: vec4<f32>,
#endif
#endif
};

@fragment
fn main(in: FragmentInput) -> @location(0) vec4<f32> {
#ifdef PROJECTION_GLOBE
    if (clippedAtAntimeridian(in.v_tile_x)) {
        discard;
    }
#endif
    let tileProps = tilePropsVector[globalIndex.value];

#ifdef ROW_PATTERN
    let pattern_from = in.v_pattern;
    let pattern_to = in.v_pattern;
#else
    let pattern_from = tileProps.pattern_from;
    let pattern_to = tileProps.pattern_to;
#endif
#ifdef ROW_BLUR
    let blur = in.v_blur;
#else
    let blur = props.blur;
#endif
#ifdef ROW_OPACITY
    let opacity = in.v_opacity;
#else
    let opacity = props.opacity;
#endif
#ifdef ROW_WIDTH
    let floorwidth = max(in.v_floorwidth, 1e-6);
#else
    let floorwidth = max(props.floorwidth, 1e-6);
#endif

    let pattern_tl_a = pattern_from.xy;
    let pattern_br_a = pattern_from.zw;
    let pattern_tl_b = pattern_to.xy;
    let pattern_br_b = pattern_to.zw;

    let pixelRatio = tileProps.scale.x;
    let tileZoomRatio = max(tileProps.scale.y, 1e-6);
    let fromScale = tileProps.scale.z;
    let toScale = tileProps.scale.w;

    let display_size_a = vec2<f32>((pattern_br_a.x - pattern_tl_a.x) / pixelRatio,
                                   (pattern_br_a.y - pattern_tl_a.y) / pixelRatio);
    let display_size_b = vec2<f32>((pattern_br_b.x - pattern_tl_b.x) / pixelRatio,
                                   (pattern_br_b.y - pattern_tl_b.y) / pixelRatio);

    let pattern_size_a = vec2<f32>(display_size_a.x * fromScale / tileZoomRatio, display_size_a.y);
    let pattern_size_b = vec2<f32>(display_size_b.x * toScale / tileZoomRatio, display_size_b.y);

    let aspect_a = display_size_a.y / floorwidth;
    let aspect_b = display_size_b.y / floorwidth;

    let dist = length(in.v_normal) * in.v_width2.x;
    let invPixelRatio = 1.0 / max(paintParams.pixel_ratio, 1e-6);
    let blur2 = (blur + invPixelRatio) * in.v_gamma_scale;
    let alpha = clamp(min(dist - (in.v_width2.y - blur2), in.v_width2.x - dist) / blur2, 0.0, 1.0);

    let patternSizeAX = max(pattern_size_a.x, 1e-6);
    let patternSizeBX = max(pattern_size_b.x, 1e-6);

    let y = 0.5 * in.v_normal.y + 0.5;

    let texel_size = 1.0 / tileProps.texsize;
    let half_texel = 0.5 * texel_size;
    // A crossfade at 0 or 1 shows one pattern, so skip the other.
    var color_a = vec4<f32>(0.0);
    if (tileProps.fade < 1.0) {
        let x_a = glMod(in.v_linesofar / patternSizeAX * aspect_a, 1.0);
        var pos_a = atlas_pos((pattern_tl_a - 1.0) * texel_size, (pattern_br_a - pattern_tl_a + 2.0) * texel_size * vec2<f32>(x_a, y));
        pos_a = clamp(pos_a, (pattern_tl_a - 1.0) * texel_size + half_texel, (pattern_br_a + 1.0) * texel_size - half_texel);
        color_a = textureSample(image, image_sampler, pos_a);
    }
    var color_b = vec4<f32>(0.0);
    if (tileProps.fade > 0.0) {
        let x_b = glMod(in.v_linesofar / patternSizeBX * aspect_b, 1.0);
        var pos_b = atlas_pos((pattern_tl_b - 1.0) * texel_size, (pattern_br_b - pattern_tl_b + 2.0) * texel_size * vec2<f32>(x_b, y));
        pos_b = clamp(pos_b, (pattern_tl_b - 1.0) * texel_size + half_texel, (pattern_br_b + 1.0) * texel_size - half_texel);
        color_b = textureSample(image, image_sampler, pos_b);
    }

    let pattern_color = mix(color_a, color_b, tileProps.fade);

#ifndef PROJECTION_GLOBE
#ifdef TILE_CLIP
    // Shift the half-open tile box [0, 8192) by 0.01 px via fwidth so pixel
    // centers on a tile seam land on the right/bottom tile rather than both
    // tiles discarding on f32 interpolation noise.
    let tile_clip_eps = fwidth(in.v_tile_clip) * 0.01;
    if (in.v_tile_clip.x < -tile_clip_eps.x || in.v_tile_clip.y <= tile_clip_eps.y
        || in.v_tile_clip.z < -tile_clip_eps.z || in.v_tile_clip.w <= tile_clip_eps.w) {
        discard;
    }
#endif
#endif
    return pattern_color * (alpha * opacity);
}
";

pub(crate) const LINE_PATTERN: WgslSource =
    WgslSource { vertex: Some(pattern_vertex!(texture)), fragment: Some(LINE_PATTERN_FRAGMENT), prelude: None };

pub(crate) const LINE_PATTERN_ROW_BUFFER: WgslSource =
    WgslSource { vertex: Some(pattern_vertex!(buffer)), fragment: Some(LINE_PATTERN_FRAGMENT), prelude: None };

/// The vertex stage of the dashed lines, which reads the rows as `$rows`
/// does.
macro_rules! sdf_vertex {
    ($rows:tt) => {
        concat!(
            line_constants!(),
            feature_rows!($rows),
            row_constants!(),
            r"

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) v_width2: vec2<f32>,
    @location(1) v_normal: vec2<f32>,
    @location(2) v_gamma_scale: f32,
    @location(3) v_tex_a: vec2<f32>,
    @location(4) v_tex_b: vec2<f32>,
    // The line's values that vary by feature in the draw, and its dash
    // length where its dash array does: the same at each of its vertices.
#ifdef ROW_COLOR
    @location(5) @interpolate(flat) v_color: vec4<f32>,
#endif
#ifdef ROW_BLUR
    @location(6) @interpolate(flat) v_blur: f32,
#endif
#ifdef ROW_OPACITY
    @location(7) @interpolate(flat) v_opacity: f32,
#endif
#ifdef ROW_FLOORWIDTH
    @location(8) @interpolate(flat) v_floorwidth: f32,
#endif
#ifdef ROW_DASHARRAY
    @location(9) @interpolate(flat) v_dash_width: f32,
#endif
#ifdef PROJECTION_GLOBE
    @location(10) v_tile_x: f32,
#else
#ifdef TILE_CLIP
    @location(10) v_tile_clip: vec4<f32>,
#endif
#endif
};

@vertex
fn main(in: VertexInput) -> VertexOutput {
    var out: VertexOutput;
    let index = globalIndex.value;
    let drawable = drawableVector[index];
",
            feature_row!(),
            r"
    // Constants
    let LINE_DISTANCE_SCALE = 2.0;

    // Unpack vertex data
    let a_extrude = vec2<f32>(f32(in.data.x), f32(in.data.y)) - 128.0;
    let v_linesofar = (floor(f32(in.data.z) * 0.25) + f32(in.data.w) * 64.0) * LINE_DISTANCE_SCALE;

    // Unpack position and normal
    let tile_pos = floor(vec2<f32>(f32(in.pos_normal.x), f32(in.pos_normal.y)) * 0.5);
    let normal = vec2<f32>(f32(in.pos_normal.x), f32(in.pos_normal.y)) - 2.0 * tile_pos;
    let v_normal = vec2<f32>(normal.x, normal.y * 2.0 - 1.0);
",
            translated_pos!(),
            r"
    let gapwidth = paint_float(props.gapwidth, row, ROW_GAPWIDTH, drawable.gapwidth_t) / 2.0;
    let offset = -paint_float(props.offset, row, ROW_OFFSET, drawable.offset_t);
    let width = paint_float(props.width, row, ROW_WIDTH, drawable.width_t);
    let opacity = paint_float(props.opacity, row, ROW_OPACITY, drawable.opacity_t);
    let floorwidth = paint_float(props.floorwidth, row, ROW_FLOORWIDTH, drawable.floorwidth_t);

    let pixel_ratio = max(paintParams.pixel_ratio, 1e-6);
    let antialiasing = 0.5 / pixel_ratio;

    let halfwidth = width / 2.0;
    let inset = gapwidth + select(0.0, antialiasing, gapwidth > 0.0);
    let outset = gapwidth + halfwidth * select(1.0, 2.0, gapwidth > 0.0) +
                 select(0.0, antialiasing, halfwidth != 0.0);
",
            cull!(),
            r"
#ifdef ROW_COLOR
    out.v_color = paint_color(props.color, row, ROW_COLOR, drawable.color_t);
#endif
#ifdef ROW_BLUR
    out.v_blur = paint_float(props.blur, row, ROW_BLUR, drawable.blur_t);
#endif
#ifdef ROW_OPACITY
    out.v_opacity = opacity;
#endif
#ifdef ROW_FLOORWIDTH
    out.v_floorwidth = floorwidth;
#endif

    // Scale the extrusion vector
    let dist = outset * a_extrude * LINE_NORMAL_SCALE;

    // Offset the line to the side: along the miter vector of a join, which
    // every vertex of the join shares, and the vertex's normal elsewhere.
    let offset2 = offset * vec2<f32>(in.offset_normal) * LINE_NORMAL_SCALE * v_normal.y;

#ifdef PROJECTION_GLOBE
    let adjustedThickness = projectLineThickness(pos.y, projectionVector[globalIndex.value]);
    let projected_no_extrude = projectTile(pos + offset2 / drawable.ratio * adjustedThickness, projectionVector[globalIndex.value]);
    let extrudedPos = pos + (offset2 + dist) / drawable.ratio * adjustedThickness;
    let position_globe = projectTile(extrudedPos, projectionVector[globalIndex.value]);
    out.v_tile_x = antimeridianClipX(extrudedPos, projectionVector[globalIndex.value]);
    let projected_extrude = position_globe - projected_no_extrude;
    let position = position_globe;
#else
    let projected_extrude = drawable.matrix * vec4<f32>(dist / drawable.ratio, 0.0, 0.0);
    let projected_offset = drawable.matrix * vec4<f32>(offset2 / drawable.ratio, 0.0, 0.0);
    let position = applyLayerDepth(drawable.matrix * vec4<f32>(pos, 0.0, 1.0) + projected_offset + projected_extrude, projectionVector[globalIndex.value]);
#ifdef TILE_CLIP
    let d = (offset2 + dist) / drawable.ratio + projectionVector[globalIndex.value].translate;
    out.v_tile_clip = vec4<f32>(pos.x + d.x, (8192.0 - pos.x) - d.x, pos.y + d.y, (8192.0 - pos.y) - d.y);
#endif
#endif

    // Calculate gamma scale
    let extrude_length_without_perspective = length(dist);
    let extrude_length_with_perspective = length(projected_extrude.xy / position.w * paintParams.units_to_pixels);

    // Calculate texture coordinates
",
            dash_patterns!(),
            r"
    let tex_a = vec2<f32>(
        v_linesofar * patternscale_a.x / floorwidth,
        v_normal.y * patternscale_a.y + tex_y_a
    );
    let tex_b = vec2<f32>(
        v_linesofar * patternscale_b.x / floorwidth,
        v_normal.y * patternscale_b.y + tex_y_b
    );

    out.position = position;
    out.v_width2 = vec2<f32>(outset, inset);
    out.v_normal = v_normal;
    out.v_gamma_scale = extrude_length_without_perspective / extrude_length_with_perspective;
    out.v_tex_a = tex_a;
    out.v_tex_b = tex_b;

    return out;
}
",
        )
    };
}

const LINE_SDF_FRAGMENT: &str = r"

struct FragmentInput {
    @location(0) v_width2: vec2<f32>,
    @location(1) v_normal: vec2<f32>,
    @location(2) v_gamma_scale: f32,
    @location(3) v_tex_a: vec2<f32>,
    @location(4) v_tex_b: vec2<f32>,
#ifdef ROW_COLOR
    @location(5) @interpolate(flat) v_color: vec4<f32>,
#endif
#ifdef ROW_BLUR
    @location(6) @interpolate(flat) v_blur: f32,
#endif
#ifdef ROW_OPACITY
    @location(7) @interpolate(flat) v_opacity: f32,
#endif
#ifdef ROW_FLOORWIDTH
    @location(8) @interpolate(flat) v_floorwidth: f32,
#endif
#ifdef ROW_DASHARRAY
    @location(9) @interpolate(flat) v_dash_width: f32,
#endif
#ifdef PROJECTION_GLOBE
    @location(10) v_tile_x: f32,
#else
#ifdef TILE_CLIP
    @location(10) v_tile_clip: vec4<f32>,
#endif
#endif
};

@fragment
fn main(in: FragmentInput) -> @location(0) vec4<f32> {
#ifdef PROJECTION_GLOBE
    if (clippedAtAntimeridian(in.v_tile_x)) {
        discard;
    }
#endif
    let tileProps = tilePropsVector[globalIndex.value];
#ifdef ROW_COLOR
    let color = in.v_color;
#else
    let color = props.color;
#endif
#ifdef ROW_BLUR
    let blur = in.v_blur;
#else
    let blur = props.blur;
#endif
#ifdef ROW_OPACITY
    let opacity = in.v_opacity;
#else
    let opacity = props.opacity;
#endif
#ifdef ROW_FLOORWIDTH
    let floorwidth = in.v_floorwidth;
#else
    let floorwidth = props.floorwidth;
#endif
#ifdef ROW_DASHARRAY
    let sdfgamma = tileProps.sdfgamma / in.v_dash_width;
#else
    let sdfgamma = tileProps.sdfgamma;
#endif

    // Calculate the distance of the pixel from the line
    let dist = length(in.v_normal) * in.v_width2.x;

    // Calculate the antialiasing fade factor
    let pixel_ratio = max(paintParams.pixel_ratio, 1e-6);
    let blur2 = (blur + 1.0 / pixel_ratio) * in.v_gamma_scale;
    let alpha = clamp(min(dist - (in.v_width2.y - blur2), in.v_width2.x - dist) / blur2, 0.0, 1.0);

    // Sample SDF texture
    let dist_a = textureSample(image, image_sampler, in.v_tex_a).r;
    let dist_b = textureSample(image, image_sampler, in.v_tex_b).r;
    let sdfdist = mix(dist_a, dist_b, tileProps.mix);

    // Calculate SDF alpha
    let sdf_alpha = smoothstep(0.5 - sdfgamma / floorwidth, 0.5 + sdfgamma / floorwidth, sdfdist);

#ifndef PROJECTION_GLOBE
#ifdef TILE_CLIP
    // Shift the half-open tile box [0, 8192) by 0.01 px via fwidth so pixel
    // centers on a tile seam land on the right/bottom tile rather than both
    // tiles discarding on f32 interpolation noise.
    let tile_clip_eps = fwidth(in.v_tile_clip) * 0.01;
    if (in.v_tile_clip.x < -tile_clip_eps.x || in.v_tile_clip.y <= tile_clip_eps.y
        || in.v_tile_clip.z < -tile_clip_eps.z || in.v_tile_clip.w <= tile_clip_eps.w) {
        discard;
    }
#endif
#endif
    return color * (alpha * opacity * sdf_alpha);
}
";

pub(crate) const LINE_SDF: WgslSource =
    WgslSource { vertex: Some(sdf_vertex!(texture)), fragment: Some(LINE_SDF_FRAGMENT), prelude: None };

pub(crate) const LINE_SDF_ROW_BUFFER: WgslSource =
    WgslSource { vertex: Some(sdf_vertex!(buffer)), fragment: Some(LINE_SDF_FRAGMENT), prelude: None };

/// The vertex stage of the plain lines, which reads the rows as `$rows`
/// does.
macro_rules! line_vertex {
    ($rows:tt) => {
        concat!(
            line_constants!(),
            feature_rows!($rows),
            row_constants!(),
            r"

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) v_width2: vec2<f32>,
    @location(1) v_normal: vec2<f32>,
    @location(2) v_gamma_scale: f32,
    // The line's values that vary by feature in the draw: the same at each
    // of its vertices.
#ifdef ROW_COLOR
    @location(3) @interpolate(flat) v_color: vec4<f32>,
#endif
#ifdef ROW_BLUR
    @location(4) @interpolate(flat) v_blur: f32,
#endif
#ifdef ROW_OPACITY
    @location(5) @interpolate(flat) v_opacity: f32,
#endif
#ifdef PROJECTION_GLOBE
    @location(6) v_tile_x: f32,
#else
#ifdef TILE_CLIP
    @location(6) v_tile_clip: vec4<f32>,
#endif
#endif
};

@vertex
fn main(in: VertexInput) -> VertexOutput {
    var out: VertexOutput;
    let drawable = drawableVector[globalIndex.value];
",
            feature_row!(inline),
            r"
    let ratio = max(drawable.ratio, 1e-6);
    let pixel_ratio = paintParams.pixel_ratio;
    let antialiasing = (1.0 / pixel_ratio) * 0.5;

    // Unpack vertex data
    let a_extrude = vec2<f32>(f32(in.data.x), f32(in.data.y)) - vec2<f32>(128.0, 128.0);
    let raw_pos = vec2<f32>(f32(in.pos_normal.x), f32(in.pos_normal.y));
    let tile_pos = floor(raw_pos * 0.5);
    var normal = raw_pos - tile_pos * 2.0;
    normal.y = normal.y * 2.0 - 1.0;
",
            translated_pos!(),
            r"
    let gapwidth = paint_float(props.gapwidth, row, ROW_GAPWIDTH, drawable.gapwidth_t) / 2.0;
    let offset = -paint_float(props.offset, row, ROW_OFFSET, drawable.offset_t);
    let width = paint_float(props.width, row, ROW_WIDTH, drawable.width_t);
    let opacity = paint_float(props.opacity, row, ROW_OPACITY, drawable.opacity_t);

    let halfwidth = width * 0.5;
    let inset = gapwidth + select(0.0, antialiasing, gapwidth > 0.0);
    let outset = gapwidth + halfwidth * select(1.0, 2.0, gapwidth > 0.0) +
                 select(0.0, antialiasing, halfwidth != 0.0);
",
            cull!(),
            r"
#ifdef ROW_COLOR
    out.v_color = paint_color(props.color, row, ROW_COLOR, drawable.color_t);
#endif
#ifdef ROW_BLUR
    out.v_blur = paint_float(props.blur, row, ROW_BLUR, drawable.blur_t);
#endif
#ifdef ROW_OPACITY
    out.v_opacity = opacity;
#endif

    // Scale the extrusion vector down to a normal and then up by the line width of this vertex
    let dist = outset * a_extrude * LINE_NORMAL_SCALE;

    // Offset the line to the side: along the miter vector of a join, which
    // every vertex of the join shares, and the vertex's normal elsewhere.
    let offset2 = offset * vec2<f32>(in.offset_normal) * LINE_NORMAL_SCALE * normal.y;

#ifdef PROJECTION_GLOBE
    let adjustedThickness = projectLineThickness(pos.y, projectionVector[globalIndex.value]);
    let projected_no_extrude = projectTile(pos + offset2 / ratio * adjustedThickness, projectionVector[globalIndex.value]);
    let extrudedPos = pos + (offset2 + dist) / ratio * adjustedThickness;
    let base = projectTile(extrudedPos, projectionVector[globalIndex.value]);
    out.v_tile_x = antimeridianClipX(extrudedPos, projectionVector[globalIndex.value]);
    let projected_extrude = base - projected_no_extrude;
#else
    let projected_extrude = drawable.matrix * vec4<f32>(dist / ratio, 0.0, 0.0);
    let projected_offset = drawable.matrix * vec4<f32>(offset2 / ratio, 0.0, 0.0);
    let base = applyLayerDepth(drawable.matrix * vec4<f32>(pos, 0.0, 1.0) + projected_offset + projected_extrude, projectionVector[globalIndex.value]);
#ifdef TILE_CLIP
    let d = (offset2 + dist) / ratio + projectionVector[globalIndex.value].translate;
    out.v_tile_clip = vec4<f32>(pos.x + d.x, (8192.0 - pos.x) - d.x, pos.y + d.y, (8192.0 - pos.y) - d.y);
#endif
#endif
    let inv_w = 1.0 / base.w;

    out.position = base;

    let extrude_length_without_perspective = length(dist);
    let extrude_length_with_perspective =
        length((projected_extrude.xy / base.w) * paintParams.units_to_pixels);
    let gamma_denom = max(extrude_length_with_perspective, 1e-6);

    out.v_width2 = vec2<f32>(outset, inset);
    out.v_normal = normal;
    out.v_gamma_scale = extrude_length_without_perspective / gamma_denom;

    return out;
}
",
        )
    };
}

const LINE_FRAGMENT: &str = r"

struct FragmentInput {
    @location(0) v_width2: vec2<f32>,
    @location(1) v_normal: vec2<f32>,
    @location(2) v_gamma_scale: f32,
#ifdef ROW_COLOR
    @location(3) @interpolate(flat) v_color: vec4<f32>,
#endif
#ifdef ROW_BLUR
    @location(4) @interpolate(flat) v_blur: f32,
#endif
#ifdef ROW_OPACITY
    @location(5) @interpolate(flat) v_opacity: f32,
#endif
#ifdef PROJECTION_GLOBE
    @location(6) v_tile_x: f32,
#else
#ifdef TILE_CLIP
    @location(6) v_tile_clip: vec4<f32>,
#endif
#endif
};

@fragment
fn main(in: FragmentInput) -> @location(0) vec4<f32> {
#ifdef PROJECTION_GLOBE
    if (clippedAtAntimeridian(in.v_tile_x)) {
        discard;
    }
#else
#ifdef TILE_CLIP
    // Shift the half-open tile box [0, 8192) by 0.01 px via fwidth so pixel
    // centers on a tile seam land on the right/bottom tile rather than both
    // tiles discarding on f32 interpolation noise.
    let tile_clip_eps = fwidth(in.v_tile_clip) * 0.01;
    if (in.v_tile_clip.x < -tile_clip_eps.x || in.v_tile_clip.y <= tile_clip_eps.y
        || in.v_tile_clip.z < -tile_clip_eps.z || in.v_tile_clip.w <= tile_clip_eps.w) {
        discard;
    }
#endif
#endif
#ifdef ROW_COLOR
    let color = in.v_color;
#else
    let color = props.color;
#endif
#ifdef ROW_BLUR
    let blur = in.v_blur;
#else
    let blur = props.blur;
#endif
#ifdef ROW_OPACITY
    let opacity = in.v_opacity;
#else
    let opacity = props.opacity;
#endif

    // Calculate the distance of the pixel from the line in pixels
    let dist = length(in.v_normal) * in.v_width2.x;

    // Calculate the antialiasing fade factor
    let antialiasing = 0.5 / paintParams.pixel_ratio;
    let blur2 = (blur + (1.0 / paintParams.pixel_ratio)) * in.v_gamma_scale;
    let denom = max(blur2, 1e-6);
    let alpha = clamp(min(dist - (in.v_width2.y - blur2), in.v_width2.x - dist) / denom, 0.0, 1.0);

    return color * (alpha * opacity);
}
";

pub(crate) const LINE: WgslSource =
    WgslSource { vertex: Some(line_vertex!(texture)), fragment: Some(LINE_FRAGMENT), prelude: None };

pub(crate) const LINE_ROW_BUFFER: WgslSource =
    WgslSource { vertex: Some(line_vertex!(buffer)), fragment: Some(LINE_FRAGMENT), prelude: None };
