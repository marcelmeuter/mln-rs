//! The WGSL of the symbols' programs.

use mln_engine::draw::ground::wgsl::ground_visibility;
use mln_engine::draw::rows::wgsl::feature_rows;
use mln_gfx::shaders::source::WgslSource;

/// The row's layout, which a draw bakes into its pipeline: how many quads a
/// row has, and where each property's values are in it (`ROW_<NAME>`), or
/// `NOT_IN_ROW` where the property takes the layer's value. The draw's key
/// sets those of its layout (`layer::SymbolType::row_layout_defines`).
macro_rules! row_constants {
    () => {
        r"
override ROW_QUADS: u32 = 1u;
override ROW_FILLCOLOR: u32 = 0xffffffffu;
override ROW_HALOCOLOR: u32 = 0xffffffffu;
override ROW_OPACITY: u32 = 0xffffffffu;
override ROW_HALOWIDTH: u32 = 0xffffffffu;
override ROW_HALOBLUR: u32 = 0xffffffffu;
"
    };
}

/// `unpack_opacity`, a symbol's fade opacity from its packed attribute.
macro_rules! unpack_opacity {
    () => {
        r"
fn unpack_opacity(packedOpacity: f32) -> vec2<f32> {
    let intOpacity = i32(packedOpacity) / 2;
    return vec2<f32>(f32(intOpacity) / 127.0, glMod(packedOpacity, 2.0));
}
"
    };
}

/// The icons' vertex stage, which reads the rows as `$rows` does.
macro_rules! icon_vertex {
    ($rows:tt) => {
        concat!(
            unpack_opacity!(),
            ground_visibility!(),
            "\n",
            feature_rows!($rows),
            row_constants!(),
            r"
struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) tex: vec2<f32>,
    // The fade opacity, times the opacity where the draw reads rows.
    @location(1) fade_opacity: f32,
    @location(3) @interpolate(flat) tex_origin: vec2<f32>,
};

@vertex
fn main(in: VertexInput) -> VertexOutput {
    var out: VertexOutput;

    let drawable = drawableVector[globalIndex.value];

    // How much of the symbol the ground in front of its anchor leaves.
#ifdef TERRAIN
    let ground_anchor = vec2<f32>(f32(in.pos_offset.x), f32(in.pos_offset.y)) + drawable.translation;
    let ground_clip = projectTileWithElevation(ground_anchor, in.height_offset, projectionVector[globalIndex.value]);
    let ground_visible = ground_visibility(ground_clip, paintParams.world_size.y / paintParams.pixel_ratio);
#else
    let ground_visible = 1.0;
#endif

    let raw_fade_opacity = unpack_opacity(in.fade_opacity);
    let fade_change = select(-paintParams.symbol_fade_change, paintParams.symbol_fade_change, raw_fade_opacity.y > 0.5);
    let fade_opacity = max(0.0, min(ground_visible, raw_fade_opacity.x + fade_change));

    // Cull vertices with zero opacity
    if (fade_opacity == 0.0) {
        out.position = vec4<f32>(c_offscreen_degenerate_triangle_location,
                                 c_offscreen_degenerate_triangle_location,
                                 c_offscreen_degenerate_triangle_location, 1.0);
        return out;
    }

    let a_pos = vec2<f32>(f32(in.pos_offset.x), f32(in.pos_offset.y));
    let a_offset = vec2<f32>(f32(in.pos_offset.z), f32(in.pos_offset.w));

    let a_tex = vec2<f32>(f32(in.data.x), f32(in.data.y));
    let a_size = vec2<f32>(f32(in.data.z), f32(in.data.w));

    let a_size_min = floor(a_size.x * 0.5);
    let a_pxoffset = vec2<f32>(f32(in.pixeloffset.x), f32(in.pixeloffset.y));
    let a_minFontScale = vec2<f32>(f32(in.pixeloffset.z), f32(in.pixeloffset.w)) / 256.0;

    let segment_angle = -in.projected_pos.z;

    let size_zoom_constant = drawable.is_size_zoom_constant != 0;
    let size_feature_constant = drawable.is_size_feature_constant != 0;
    var size: f32;
    if (!size_zoom_constant && !size_feature_constant) {
        size = mix(a_size_min, a_size.y, drawable.size_t) / 128.0;
    } else if (size_zoom_constant && !size_feature_constant) {
        size = a_size_min / 128.0;
    } else {
        size = drawable.size;
    }

    let projection = projectionVector[globalIndex.value];
    let translated_a_pos = a_pos + drawable.translation;
    let projectedPoint = projectTileWithElevation(translated_a_pos, in.height_offset, projection);
    if (drawable.pitch_with_map == 0) {
        // A screen-aligned label puts its clip Z at 0 and W at 1 after dividing
        // by the anchor's W, bypassing GPU near/far clipping. Drop anchors at
        // or behind the camera (negative W would invert them into the sky), and
        // anchors past the horizon: on the globe, sea-level anchors past the
        // horizon plane (raised labels are left to placement's line-of-sight
        // test); on a flat map, anchors past the far plane once the horizon is
        // in view.
#ifdef PROJECTION_GLOBE
        let past_horizon = in.height_offset <= 0.0 && projectedPoint.z > projectedPoint.w;
#else
        let past_horizon = paintParams.shows_horizon != 0 && projectedPoint.z > projectedPoint.w;
#endif
        if (projectedPoint.w <= 0.0 || past_horizon) {
            out.position = vec4<f32>(c_offscreen_degenerate_triangle_location,
                                     c_offscreen_degenerate_triangle_location,
                                     c_offscreen_degenerate_triangle_location, 1.0);
            return out;
        }
    }
    // The row is read only for a quad that the tests above keep.
#ifdef FEATURE_ROWS
    let row = load_row(in.feature, ROW_QUADS);
    let layer_opacity = select(props.icon_opacity, props.text_opacity, drawable.is_text_prop != 0);
    let paint_opacity = paint_float(layer_opacity, row, ROW_OPACITY, drawable.opacity_t);
    let final_opacity = paint_opacity * fade_opacity;
    if (final_opacity == 0.0) {
        out.position = vec4<f32>(c_offscreen_degenerate_triangle_location,
                                 c_offscreen_degenerate_triangle_location,
                                 c_offscreen_degenerate_triangle_location, 1.0);
        return out;
    }
#else
    let final_opacity = fade_opacity;
#endif
    let camera_to_anchor_distance = projectedPoint.w;
    let pitch_with_map = drawable.pitch_with_map != 0;
    let distance_ratio = select(
        paintParams.camera_to_center_distance / camera_to_anchor_distance,
        camera_to_anchor_distance / paintParams.camera_to_center_distance,
        pitch_with_map
    );
    let perspective_ratio = clamp(0.5 + 0.5 * distance_ratio, 0.0, 4.0);

    if (drawable.is_offset == 0) {
        size *= perspective_ratio;
    }

    let is_text = drawable.is_text_prop != 0;
    let fontScale = select(size, size / 24.0, is_text);

    var symbol_rotation = 0.0;
    if (drawable.rotate_symbol != 0) {
        let offsetProjectedPoint = projectTileWithElevation(translated_a_pos + vec2<f32>(1.0, 0.0), in.height_offset, projection);
        let a = projectedPoint.xy / projectedPoint.w;
        let b = offsetProjectedPoint.xy / offsetProjectedPoint.w;
        symbol_rotation = atan2((b.y - a.y) / paintParams.aspect_ratio, b.x - a.x);
    }

    let angle_sin = sin(segment_angle + symbol_rotation);
    let angle_cos = cos(segment_angle + symbol_rotation);
    let rotation_matrix = mat2x2<f32>(angle_cos, -angle_sin, angle_sin, angle_cos);

    var projected_pos: vec4<f32>;
    if (drawable.is_along_line != 0 || drawable.is_variable_anchor != 0) {
        // A glyph along a line stands at its own height, which the label's
        // layout gives it; a label at a variable anchor at its anchor's.
        let height = select(in.height_offset, in.projected_pos.w, drawable.is_along_line != 0);
        projected_pos = vec4<f32>(in.projected_pos.xy, height, 1.0);
    } else if (drawable.pitch_with_map != 0) {
        projected_pos = drawable.label_plane_matrix * vec4<f32>(in.projected_pos.xy + drawable.translation, in.height_offset, 1.0);
    } else {
        projected_pos = drawable.label_plane_matrix * projectTileWithElevation(in.projected_pos.xy + drawable.translation, in.height_offset, projection);
    }
    let z = select(0.0, projected_pos.z / projected_pos.w, drawable.pitch_with_map != 0);

    var projectionScaling = 1.0;
#ifdef PROJECTION_GLOBE
    if (drawable.pitch_with_map != 0) {
        let anchor_pos_tile_y = (drawable.coord_matrix * vec4<f32>(projected_pos.xy / projected_pos.w, z, 1.0)).y;
        projectionScaling = mix(projectionScaling, 1.0 / circumferenceRatioAtTileY(anchor_pos_tile_y, projection) * drawable.pitched_scale, projection.projection_transition);
    }
#endif
    let posOffset = a_offset * max(a_minFontScale, vec2<f32>(fontScale)) / 32.0 + a_pxoffset / 16.0;
    var position = drawable.coord_matrix * vec4<f32>(projected_pos.xy / projected_pos.w + rotation_matrix * posOffset * projectionScaling, z, 1.0);
    if (drawable.pitch_with_map != 0) {
        position = projectTileWithElevation(position.xy, position.z, projection);
    }

    out.position = applyLayerDepth(position, projection);
    let tex_origin = vec2<f32>(f32(in.tex_origin.x), f32(in.tex_origin.y));
    out.tex = (a_tex - tex_origin) / drawable.texsize;
    out.tex_origin = tex_origin / drawable.texsize;
    out.fade_opacity = final_opacity;

    return out;
}
"
        )
    };
}

const ICON_FRAGMENT: &str = r"
struct FragmentInput {
    @location(0) tex: vec2<f32>,
    @location(1) fade_opacity: f32,
    @location(3) @interpolate(flat) tex_origin: vec2<f32>,
};

@fragment
fn main(in: FragmentInput) -> @location(0) vec4<f32> {
#ifdef FEATURE_ROWS
    // The vertex stage multiplies the opacity in.
    let opacity = in.fade_opacity;
#else
    let drawable = drawableVector[globalIndex.value];
    let base_opacity = select(props.icon_opacity, props.text_opacity, drawable.is_text_prop != 0);
    let opacity = base_opacity * in.fade_opacity;
#endif
    return textureSample(texture, texture_sampler, atlas_pos(in.tex_origin, in.tex)) * opacity;
}
";

const ICON_PRELUDE: &str = r"
const c_offscreen_degenerate_triangle_location: f32 = -2.0;
";

const SDF_PRELUDE: &str = r"
const c_offscreen_degenerate_triangle_location: f32 = -2.0;
const SDF_PX: f32 = 8.0;
";

pub(crate) const SYMBOL_ICON: WgslSource =
    WgslSource { vertex: Some(icon_vertex!(texture)), fragment: Some(ICON_FRAGMENT), prelude: Some(ICON_PRELUDE) };

pub(crate) const SYMBOL_ICON_ROW_BUFFER: WgslSource =
    WgslSource { vertex: Some(icon_vertex!(buffer)), fragment: Some(ICON_FRAGMENT), prelude: Some(ICON_PRELUDE) };

/// The vertex stage of text and SDF icons, which reads the rows as `$rows`
/// does.
macro_rules! sdf_vertex {
    ($rows:tt) => {
        concat!(
            unpack_opacity!(),
            ground_visibility!(),
            "\n",
            feature_rows!($rows),
            row_constants!(),
            r"
struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) tex: vec2<f32>,
    @location(1) fade_opacity: f32,
    @location(2) gamma_scaled: f32,
    @location(3) halo_edge: f32,
    // Whether the quad is a halo's: the first instance's, where the draw
    // draws halos, and the fill's otherwise.
    @location(7) @interpolate(flat) is_halo: u32,
#ifdef PER_FEATURE_COLOR
    // The halo's color, or the fill's: the same at each corner of the quad.
    @location(4) @interpolate(flat) color: vec4<f32>,
#endif
    @location(9) @interpolate(flat) tex_origin: vec2<f32>,
};

@vertex
fn main(in: VertexInput, @builtin(instance_index) instance_index: u32) -> VertexOutput {
    var out: VertexOutput;

    let drawable = drawableVector[globalIndex.value];

    // How much of the symbol the ground in front of its anchor leaves.
#ifdef TERRAIN
    let ground_anchor = vec2<f32>(f32(in.pos_offset.x), f32(in.pos_offset.y)) + drawable.translation;
    let ground_clip = projectTileWithElevation(ground_anchor, in.height_offset, projectionVector[globalIndex.value]);
    let ground_visible = ground_visibility(ground_clip, paintParams.world_size.y / paintParams.pixel_ratio);
#else
    let ground_visible = 1.0;
#endif

    let fade_opacity = unpack_opacity(in.fade_opacity);
    let fade_change = select(-paintParams.symbol_fade_change, paintParams.symbol_fade_change, fade_opacity.y > 0.5);
    let fo = max(0.0, min(ground_visible, fade_opacity.x + fade_change));

    // Cull vertices with zero opacity
    if (fo == 0.0) {
        out.position = vec4<f32>(c_offscreen_degenerate_triangle_location,
                                 c_offscreen_degenerate_triangle_location,
                                 c_offscreen_degenerate_triangle_location, 1.0);
        return out;
    }

    let a_pos = vec2<f32>(f32(in.pos_offset.x), f32(in.pos_offset.y));
    let a_offset = vec2<f32>(f32(in.pos_offset.z), f32(in.pos_offset.w));

    let a_tex = vec2<f32>(f32(in.data.x), f32(in.data.y));
    let a_size = vec2<f32>(f32(in.data.z), f32(in.data.w));

    let a_size_min = floor(a_size.x * 0.5);
    let a_pxoffset = vec2<f32>(f32(in.pixeloffset.x), f32(in.pixeloffset.y));

    let segment_angle = -in.projected_pos.z;

    var size: f32;
    let size_zoom_constant = drawable.is_size_zoom_constant != 0;
    let size_feature_constant = drawable.is_size_feature_constant != 0;
    if (!size_zoom_constant && !size_feature_constant) {
        size = mix(a_size_min, a_size.y, drawable.size_t) / 128.0;
    } else if (size_zoom_constant && !size_feature_constant) {
        size = a_size_min / 128.0;
    } else {
        size = drawable.size;
    }

    let projection = projectionVector[globalIndex.value];
    let translated_a_pos = a_pos + drawable.translation;
    let projectedPoint = projectTileWithElevation(translated_a_pos, in.height_offset, projection);
    if (drawable.pitch_with_map == 0) {
        // A screen-aligned label puts its clip Z at 0 and W at 1 after dividing
        // by the anchor's W, bypassing GPU near/far clipping. Drop anchors at
        // or behind the camera (negative W would invert them into the sky), and
        // anchors past the horizon: on the globe, sea-level anchors past the
        // horizon plane (raised labels are left to placement's line-of-sight
        // test); on a flat map, anchors past the far plane once the horizon is
        // in view.
#ifdef PROJECTION_GLOBE
        let past_horizon = in.height_offset <= 0.0 && projectedPoint.z > projectedPoint.w;
#else
        let past_horizon = paintParams.shows_horizon != 0 && projectedPoint.z > projectedPoint.w;
#endif
        if (projectedPoint.w <= 0.0 || past_horizon) {
            out.position = vec4<f32>(c_offscreen_degenerate_triangle_location,
                                     c_offscreen_degenerate_triangle_location,
                                     c_offscreen_degenerate_triangle_location, 1.0);
            return out;
        }
    }
    // The row is read only for a quad that the tests above keep.
#ifdef FEATURE_ROWS
    let row = load_row(in.feature, ROW_QUADS);
    let layer_opacity = select(props.icon_opacity, props.text_opacity, drawable.is_text_prop != 0);
    let opacity = paint_float(layer_opacity, row, ROW_OPACITY, drawable.opacity_t);
    if (opacity == 0.0) {
        out.position = vec4<f32>(c_offscreen_degenerate_triangle_location,
                                 c_offscreen_degenerate_triangle_location,
                                 c_offscreen_degenerate_triangle_location, 1.0);
        return out;
    }
#else
    let row = 0u;
#endif
    let camera_to_anchor_distance = projectedPoint.w;
    let pitch_with_map = drawable.pitch_with_map != 0;
    let distance_ratio = select(
        paintParams.camera_to_center_distance / camera_to_anchor_distance,
        camera_to_anchor_distance / paintParams.camera_to_center_distance,
        pitch_with_map
    );
    let perspective_ratio = clamp(0.5 + 0.5 * distance_ratio, 0.0, 4.0);

    if (drawable.is_offset == 0) {
        size *= perspective_ratio;
    }

    let is_text = drawable.is_text_prop != 0;
    let fontScale = select(size, size / 24.0, is_text);

    var symbol_rotation = 0.0;
    if (drawable.rotate_symbol != 0) {
        let offsetProjectedPoint = projectTileWithElevation(translated_a_pos + vec2<f32>(1.0, 0.0), in.height_offset, projection);
        let a = projectedPoint.xy / projectedPoint.w;
        let b = offsetProjectedPoint.xy / offsetProjectedPoint.w;
        symbol_rotation = atan2((b.y - a.y) / paintParams.aspect_ratio, b.x - a.x);
    }

    let angle_sin = sin(segment_angle + symbol_rotation);
    let angle_cos = cos(segment_angle + symbol_rotation);
    let rotation_matrix = mat2x2<f32>(angle_cos, -angle_sin, angle_sin, angle_cos);

    var projected_pos: vec4<f32>;
    if (drawable.is_along_line != 0 || drawable.is_variable_anchor != 0) {
        // A glyph along a line stands at its own height, which the label's
        // layout gives it; a label at a variable anchor at its anchor's.
        let height = select(in.height_offset, in.projected_pos.w, drawable.is_along_line != 0);
        projected_pos = vec4<f32>(in.projected_pos.xy, height, 1.0);
    } else if (drawable.pitch_with_map != 0) {
        projected_pos = drawable.label_plane_matrix * vec4<f32>(in.projected_pos.xy + drawable.translation, in.height_offset, 1.0);
    } else {
        projected_pos = drawable.label_plane_matrix * projectTileWithElevation(in.projected_pos.xy + drawable.translation, in.height_offset, projection);
    }
    let z = select(0.0, projected_pos.z / projected_pos.w, drawable.pitch_with_map != 0);

    var projectionScaling = 1.0;
#ifdef PROJECTION_GLOBE
    if (drawable.pitch_with_map != 0) {
        let anchor_pos_tile_y = (drawable.coord_matrix * vec4<f32>(projected_pos.xy / projected_pos.w, z, 1.0)).y;
        projectionScaling = mix(projectionScaling, 1.0 / circumferenceRatioAtTileY(anchor_pos_tile_y, projection) * drawable.pitched_scale, projection.projection_transition);
    }
#endif
    let pos_rot = a_offset / 32.0 * fontScale + a_pxoffset;
    var position = drawable.coord_matrix * vec4<f32>(projected_pos.xy / projected_pos.w + rotation_matrix * pos_rot * projectionScaling, z, 1.0);
    if (drawable.pitch_with_map != 0) {
        position = projectTileWithElevation(position.xy, position.z, projection);
    }

    out.position = applyLayerDepth(position, projection);
    let tex_origin = vec2<f32>(f32(in.tex_origin.x), f32(in.tex_origin.y));
    out.tex = (a_tex - tex_origin) / drawable.texsize;
    out.tex_origin = tex_origin / drawable.texsize;
    let gamma_scale = position.w;
#ifdef FEATURE_ROWS
    out.fade_opacity = fo * opacity;
#else
    out.fade_opacity = fo;
#endif

    // A glyph's edge's gamma, scaled by clip w, and the inner edge of its
    // halo: the same over a quad but for the clip w, which interpolates
    // linearly.
    let halo_width = paint_float(select(props.icon_halo_width, props.text_halo_width, is_text), row,
                                 ROW_HALOWIDTH, drawable.halo_width_t);
    let halo_blur = paint_float(select(props.icon_halo_blur, props.text_halo_blur, is_text), row,
                                ROW_HALOBLUR, drawable.halo_blur_t);
    let EDGE_GAMMA = 0.105 / paintParams.pixel_ratio;
    out.is_halo = select(0u, 1u, drawable.draws_halo != 0 && instance_index == 0u);
    let halo_blur_gamma = select(0.0, halo_blur * 1.19 / SDF_PX, out.is_halo != 0u);
    out.gamma_scaled = (halo_blur_gamma + EDGE_GAMMA) / (fontScale * drawable.gamma_scale) * gamma_scale;
    out.halo_edge = (6.0 - halo_width / fontScale) / SDF_PX;
#ifdef PER_FEATURE_COLOR
    if (out.is_halo != 0u) {
        out.color = paint_color(select(props.icon_halo_color, props.text_halo_color, is_text), row,
                                ROW_HALOCOLOR, drawable.halo_color_t);
    } else {
        out.color = paint_color(select(props.icon_fill_color, props.text_fill_color, is_text), row,
                                ROW_FILLCOLOR, drawable.fill_color_t);
    }
#endif

    return out;
}
"
        )
    };
}

const SDF_FRAGMENT: &str = r"
struct FragmentInput {
    @location(0) tex: vec2<f32>,
    @location(1) fade_opacity: f32,
    @location(2) gamma_scaled: f32,
    @location(3) halo_edge: f32,
    @location(7) @interpolate(flat) is_halo: u32,
#ifdef PER_FEATURE_COLOR
    @location(4) @interpolate(flat) color: vec4<f32>,
#endif
    @location(9) @interpolate(flat) tex_origin: vec2<f32>,
};

@fragment
fn main(in: FragmentInput) -> @location(0) vec4<f32> {
    let drawable = drawableVector[globalIndex.value];
#ifdef PER_FEATURE_COLOR
    // The vertex stage chose the halo's color or the fill's.
    let fill_color = in.color;
    let halo_color = in.color;
#else
    let fill_color = select(props.icon_fill_color, props.text_fill_color, drawable.is_text_prop != 0);
    let halo_color = select(props.icon_halo_color, props.text_halo_color, drawable.is_text_prop != 0);
#endif
#ifdef FEATURE_ROWS
    let opacity = in.fade_opacity;
#else
    let opacity = select(props.icon_opacity, props.text_opacity, drawable.is_text_prop != 0) * in.fade_opacity;
#endif

    let color = select(fill_color, halo_color, in.is_halo != 0u);
    let gamma_scaled = in.gamma_scaled;

    // For halos, offset the inner edge outward to create the ring
    var inner_edge = (256.0 - 64.0) / 256.0;
    if (in.is_halo != 0u) {
        inner_edge = inner_edge + gamma_scaled;
    }

    let sample = textureSample(texture, texture_sampler, atlas_pos(in.tex_origin, in.tex));
    let dist = select(sample.a, sample.r, drawable.is_text_prop != 0);
    var alpha = smoothstep(inner_edge - gamma_scaled, inner_edge + gamma_scaled, dist);

    // When drawing halos, make the inside transparent so the fill can show through
    if (in.is_halo != 0u) {
        alpha = min(smoothstep(in.halo_edge - gamma_scaled, in.halo_edge + gamma_scaled, dist), 1.0 - alpha);
    }

    let coverage = alpha * opacity;
    let outAlpha = color.a * coverage;

    return vec4<f32>(color.rgb * coverage, outAlpha);
}
";

pub(crate) const SYMBOL_SDF: WgslSource =
    WgslSource { vertex: Some(sdf_vertex!(texture)), fragment: Some(SDF_FRAGMENT), prelude: Some(SDF_PRELUDE) };

pub(crate) const SYMBOL_SDF_ROW_BUFFER: WgslSource =
    WgslSource { vertex: Some(sdf_vertex!(buffer)), fragment: Some(SDF_FRAGMENT), prelude: Some(SDF_PRELUDE) };

/// The vertex stage of text with icons, which reads the rows as `$rows`
/// does.
macro_rules! text_and_icon_vertex {
    ($rows:tt) => {
        concat!(
            unpack_opacity!(),
            ground_visibility!(),
            "\n",
            feature_rows!($rows),
            row_constants!(),
            r"
struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) tex: vec2<f32>,
    @location(1) fade_opacity: f32,
    @location(2) gamma_scaled: f32,
    @location(3) halo_edge: f32,
    // Whether the quad is a halo's: the first instance's, where the draw
    // draws halos, and the fill's otherwise.
    @location(7) @interpolate(flat) is_halo: u32,
    @location(4) is_icon: f32,
#ifdef PER_FEATURE_COLOR
    // The halo's color, or the fill's: the same at each corner of the quad.
    @location(5) @interpolate(flat) color: vec4<f32>,
#endif
    @location(10) @interpolate(flat) tex_origin: vec2<f32>,
};

const SDF = 1.0;
const ICON = 0.0;

@vertex
fn main(in: VertexInput, @builtin(instance_index) instance_index: u32) -> VertexOutput {
    var out: VertexOutput;

    let drawable = drawableVector[globalIndex.value];

    // How much of the symbol the ground in front of its anchor leaves.
#ifdef TERRAIN
    let ground_anchor = vec2<f32>(f32(in.pos_offset.x), f32(in.pos_offset.y)) + drawable.translation;
    let ground_clip = projectTileWithElevation(ground_anchor, in.height_offset, projectionVector[globalIndex.value]);
    let ground_visible = ground_visibility(ground_clip, paintParams.world_size.y / paintParams.pixel_ratio);
#else
    let ground_visible = 1.0;
#endif

    let fade_opacity = unpack_opacity(in.fade_opacity);
    let fade_change = select(-paintParams.symbol_fade_change, paintParams.symbol_fade_change, fade_opacity.y > 0.5);
    let fo = max(0.0, min(ground_visible, fade_opacity.x + fade_change));

    // Cull vertices with zero opacity
    if (fo == 0.0) {
        out.position = vec4<f32>(c_offscreen_degenerate_triangle_location,
                                 c_offscreen_degenerate_triangle_location,
                                 c_offscreen_degenerate_triangle_location, 1.0);
        return out;
    }

    let a_pos = vec2<f32>(f32(in.pos_offset.x), f32(in.pos_offset.y));
    let a_offset = vec2<f32>(f32(in.pos_offset.z), f32(in.pos_offset.w));

    let a_tex = vec2<f32>(f32(in.data.x), f32(in.data.y));
    let a_size = vec2<f32>(f32(in.data.z), f32(in.data.w));

    let a_size_min = floor(a_size.x * 0.5);
    let is_sdf = a_size.x - 2.0 * a_size_min;

    let segment_angle = -in.projected_pos.z;

    let size_zoom_constant = drawable.is_size_zoom_constant != 0;
    let size_feature_constant = drawable.is_size_feature_constant != 0;
    var size: f32;
    if (!size_zoom_constant && !size_feature_constant) {
        size = mix(a_size_min, a_size.y, drawable.size_t) / 128.0;
    } else if (size_zoom_constant && !size_feature_constant) {
        size = a_size_min / 128.0;
    } else {
        size = drawable.size;
    }

    let projection = projectionVector[globalIndex.value];
    let translated_a_pos = a_pos + drawable.translation;
    let projectedPoint = projectTileWithElevation(translated_a_pos, in.height_offset, projection);
    if (drawable.pitch_with_map == 0) {
        // A screen-aligned label puts its clip Z at 0 and W at 1 after dividing
        // by the anchor's W, bypassing GPU near/far clipping. Drop anchors at
        // or behind the camera (negative W would invert them into the sky), and
        // anchors past the horizon: on the globe, sea-level anchors past the
        // horizon plane (raised labels are left to placement's line-of-sight
        // test); on a flat map, anchors past the far plane once the horizon is
        // in view.
#ifdef PROJECTION_GLOBE
        let past_horizon = in.height_offset <= 0.0 && projectedPoint.z > projectedPoint.w;
#else
        let past_horizon = paintParams.shows_horizon != 0 && projectedPoint.z > projectedPoint.w;
#endif
        if (projectedPoint.w <= 0.0 || past_horizon) {
            out.position = vec4<f32>(c_offscreen_degenerate_triangle_location,
                                     c_offscreen_degenerate_triangle_location,
                                     c_offscreen_degenerate_triangle_location, 1.0);
            return out;
        }
    }
    // The row is read only for a quad that the tests above keep.
#ifdef FEATURE_ROWS
    let row = load_row(in.feature, ROW_QUADS);
    let layer_opacity = select(props.icon_opacity, props.text_opacity, drawable.is_text_prop != 0);
    let opacity = paint_float(layer_opacity, row, ROW_OPACITY, drawable.opacity_t);
    if (opacity == 0.0) {
        out.position = vec4<f32>(c_offscreen_degenerate_triangle_location,
                                 c_offscreen_degenerate_triangle_location,
                                 c_offscreen_degenerate_triangle_location, 1.0);
        return out;
    }
#else
    let row = 0u;
#endif
    let camera_to_anchor_distance = projectedPoint.w;
    let pitch_with_map = drawable.pitch_with_map != 0;
    let distance_ratio = select(
        paintParams.camera_to_center_distance / camera_to_anchor_distance,
        camera_to_anchor_distance / paintParams.camera_to_center_distance,
        pitch_with_map
    );
    let perspective_ratio = clamp(0.5 + 0.5 * distance_ratio, 0.0, 4.0);

    if (drawable.is_offset == 0) {
        size *= perspective_ratio;
    }

    let fontScale = size / 24.0;

    var symbol_rotation = 0.0;
    if (drawable.rotate_symbol != 0) {
        let offsetProjectedPoint = projectTileWithElevation(translated_a_pos + vec2<f32>(1.0, 0.0), in.height_offset, projection);
        let a = projectedPoint.xy / projectedPoint.w;
        let b = offsetProjectedPoint.xy / offsetProjectedPoint.w;
        symbol_rotation = atan2((b.y - a.y) / paintParams.aspect_ratio, b.x - a.x);
    }

    let angle_sin = sin(segment_angle + symbol_rotation);
    let angle_cos = cos(segment_angle + symbol_rotation);
    let rotation_matrix = mat2x2<f32>(angle_cos, -angle_sin, angle_sin, angle_cos);

    var projected_pos: vec4<f32>;
    if (drawable.is_along_line != 0 || drawable.is_variable_anchor != 0) {
        // A glyph along a line stands at its own height, which the label's
        // layout gives it; a label at a variable anchor at its anchor's.
        let height = select(in.height_offset, in.projected_pos.w, drawable.is_along_line != 0);
        projected_pos = vec4<f32>(in.projected_pos.xy, height, 1.0);
    } else if (drawable.pitch_with_map != 0) {
        projected_pos = drawable.label_plane_matrix * vec4<f32>(in.projected_pos.xy + drawable.translation, in.height_offset, 1.0);
    } else {
        projected_pos = drawable.label_plane_matrix * projectTileWithElevation(in.projected_pos.xy + drawable.translation, in.height_offset, projection);
    }
    let z = select(0.0, projected_pos.z / projected_pos.w, drawable.pitch_with_map != 0);

    var projectionScaling = 1.0;
#ifdef PROJECTION_GLOBE
    if (drawable.pitch_with_map != 0 && drawable.is_along_line == 0) {
        let anchor_pos_tile_y = (drawable.coord_matrix * vec4<f32>(projected_pos.xy / projected_pos.w, z, 1.0)).y;
        projectionScaling = mix(projectionScaling, 1.0 / circumferenceRatioAtTileY(anchor_pos_tile_y, projection) * drawable.pitched_scale, projection.projection_transition);
    }
#endif
    let pos_rot = a_offset / 32.0 * fontScale;
    var position = drawable.coord_matrix * vec4<f32>(projected_pos.xy / projected_pos.w + rotation_matrix * pos_rot * projectionScaling, z, 1.0);
    if (drawable.pitch_with_map != 0) {
        position = projectTileWithElevation(position.xy, position.z, projection);
    }
    let gamma_scale = position.w;
    let is_icon = select(1.0, 0.0, is_sdf == SDF);

    out.position = applyLayerDepth(position, projection);

    let inv_tex = 1.0 / select(drawable.texsize, drawable.texsize_icon, is_icon != 0.0);
    let tex_origin = vec2<f32>(f32(in.tex_origin.x), f32(in.tex_origin.y));
    out.tex = (a_tex - tex_origin) * inv_tex;
    out.tex_origin = tex_origin * inv_tex;
#ifdef FEATURE_ROWS
    out.fade_opacity = fo * opacity;
#else
    out.fade_opacity = fo;
#endif

    // A glyph's edge's gamma, scaled by clip w, and the inner edge of its
    // halo: the same over a quad but for the clip w, which interpolates
    // linearly.
    let is_text = drawable.is_text_prop != 0;
    let halo_width = paint_float(select(props.icon_halo_width, props.text_halo_width, is_text), row,
                                 ROW_HALOWIDTH, drawable.halo_width_t);
    let halo_blur = paint_float(select(props.icon_halo_blur, props.text_halo_blur, is_text), row,
                                ROW_HALOBLUR, drawable.halo_blur_t);
    let EDGE_GAMMA = 0.105 / paintParams.pixel_ratio;
    out.is_halo = select(0u, 1u, drawable.draws_halo != 0 && instance_index == 0u);
    let halo_blur_gamma = select(0.0, halo_blur * 1.19 / SDF_PX, out.is_halo != 0u);
    out.gamma_scaled = (halo_blur_gamma + EDGE_GAMMA) / (fontScale * drawable.gamma_scale) * gamma_scale;
    out.halo_edge = (6.0 - halo_width / fontScale) / SDF_PX;
    out.is_icon = is_icon;

#ifdef PER_FEATURE_COLOR
    if (out.is_halo != 0u) {
        out.color = paint_color(select(props.icon_halo_color, props.text_halo_color, is_text), row,
                                ROW_HALOCOLOR, drawable.halo_color_t);
    } else {
        out.color = paint_color(select(props.icon_fill_color, props.text_fill_color, is_text), row,
                                ROW_FILLCOLOR, drawable.fill_color_t);
    }
#endif

    return out;
}
"
        )
    };
}

const TEXT_AND_ICON_FRAGMENT: &str = r"
struct FragmentInput {
    @location(0) tex: vec2<f32>,
    @location(1) fade_opacity: f32,
    @location(2) gamma_scaled: f32,
    @location(3) halo_edge: f32,
    @location(7) @interpolate(flat) is_halo: u32,
    @location(4) is_icon: f32,
#ifdef PER_FEATURE_COLOR
    @location(5) @interpolate(flat) color: vec4<f32>,
#endif
    @location(10) @interpolate(flat) tex_origin: vec2<f32>,
};

@fragment
fn main(in: FragmentInput) -> @location(0) vec4<f32> {
    let drawable = drawableVector[globalIndex.value];
#ifdef PER_FEATURE_COLOR
    // The vertex stage chose the halo's color or the fill's.
    let fill_color = in.color;
    let halo_color = in.color;
#else
    let fill_color = select(props.icon_fill_color, props.text_fill_color, drawable.is_text_prop != 0);
    let halo_color = select(props.icon_halo_color, props.text_halo_color, drawable.is_text_prop != 0);
#endif
#ifdef FEATURE_ROWS
    let opacity = in.fade_opacity;
#else
    let opacity = select(props.icon_opacity, props.text_opacity, drawable.is_text_prop != 0) * in.fade_opacity;
#endif

    if (in.is_icon != 0.0) {
        let alpha = opacity;
        let iconSample = textureSampleLevel(texture_icon, texture_icon_sampler, atlas_pos(in.tex_origin, in.tex), 0.0);
        return iconSample * alpha;
    }

    let color = select(fill_color, halo_color, in.is_halo != 0u);
    let gamma_scaled = in.gamma_scaled;

    // For halos, offset the inner edge outward to create the ring
    var inner_edge = (256.0 - 64.0) / 256.0;
    if (in.is_halo != 0u) {
        inner_edge = inner_edge + gamma_scaled;
    }

    let dist = textureSampleLevel(texture, texture_sampler, atlas_pos(in.tex_origin, in.tex), 0.0).r;
    var alpha = smoothstep(inner_edge - gamma_scaled, inner_edge + gamma_scaled, dist);

    // When drawing halos, make the inside transparent so the fill can show through
    if (in.is_halo != 0u) {
        alpha = min(smoothstep(in.halo_edge - gamma_scaled, in.halo_edge + gamma_scaled, dist), 1.0 - alpha);
    }

    let coverage = alpha * opacity;
    let outAlpha = color.a * coverage;

    return vec4<f32>(color.rgb * coverage, outAlpha);
}
";

pub(crate) const SYMBOL_TEXT_AND_ICON: WgslSource = WgslSource {
    vertex: Some(text_and_icon_vertex!(texture)),
    fragment: Some(TEXT_AND_ICON_FRAGMENT),
    prelude: Some(SDF_PRELUDE),
};

pub(crate) const SYMBOL_TEXT_AND_ICON_ROW_BUFFER: WgslSource = WgslSource {
    vertex: Some(text_and_icon_vertex!(buffer)),
    fragment: Some(TEXT_AND_ICON_FRAGMENT),
    prelude: Some(SDF_PRELUDE),
};
