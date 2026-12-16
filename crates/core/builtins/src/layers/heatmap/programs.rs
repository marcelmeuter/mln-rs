//! The heatmaps' programs.

use mln_engine::draw::POS;
use mln_engine::draw::ground::GROUND_HEIGHT;
use mln_engine::draw::rows::{FEATURE, FEATURE_ROWS_TEXTURE, feature_rows_buffer};
use mln_gfx::shaders::program::{Attribute, Program, ProgramBuffer, ProgramTexture, Projection, Stages};
use mln_gfx::shaders::source::Sources;

use super::ubo::{HeatmapDrawableUBO, HeatmapEvaluatedPropsUBO, HeatmapTexturePropsUBO};
use super::{glsl, msl, wgsl};
use crate::layers::point_grid::EXTRUDE;
use crate::shaders::IMAGE;

/// The attributes of the heatmaps' kernel programs: a vertex's position,
/// and, where a draw reads rows, its feature's row.
const ATTRIBUTES: &[Attribute] = &[POS, FEATURE, GROUND_HEIGHT];

/// The heatmaps' kernel program, which draws each point's kernel into the
/// layer's target. A draw reads each paint value from the layer's block,
/// or, where it varies by feature, from the row of its vertex's feature, as
/// its key's row layout says, or from its own row in its block, where every
/// feature of its tile has the same values (`ROW_INLINE`). It reads the
/// features' rows from a texture, of a texel per four words.
pub static HEATMAP: Program = Program {
    name: "HeatmapShader",
    buffers: &[
        ProgramBuffer::storage::<HeatmapDrawableUBO>("drawableVector", Stages::Vertex),
        ProgramBuffer::uniform::<HeatmapEvaluatedPropsUBO>("props", 0, Stages::Both),
    ],
    paint_params: None,
    projection: Projection::PerDraw,
    clip_layer_depth: false,
    attributes: ATTRIBUTES,
    instance_attributes: &[],
    textures: &[FEATURE_ROWS_TEXTURE],
    properties: &[],
    defines: &["FEATURE_ROWS", "ROW_INLINE"],
    sources: Sources::NONE.wgsl(&wgsl::HEATMAP).msl(&msl::HEATMAP).glsl(&glsl::HEATMAP).glsl_es(&glsl::HEATMAP_ES),
};

/// [`HEATMAP`], reading the rows from a storage buffer, on a device that
/// binds vertex buffers.
pub static HEATMAP_ROW_BUFFER: Program = Program {
    name: "HeatmapRowBufferShader",
    buffers: &[
        ProgramBuffer::storage::<HeatmapDrawableUBO>("drawableVector", Stages::Vertex),
        ProgramBuffer::uniform::<HeatmapEvaluatedPropsUBO>("props", 0, Stages::Both),
        feature_rows_buffer(0),
    ],
    paint_params: None,
    projection: Projection::PerDraw,
    clip_layer_depth: false,
    attributes: ATTRIBUTES,
    instance_attributes: &[],
    textures: &[],
    properties: &[],
    defines: &["FEATURE_ROWS", "ROW_INLINE"],
    // No GL ES, whose vertex stages read no storage buffers.
    sources: Sources::NONE
        .wgsl(&wgsl::HEATMAP_ROW_BUFFER)
        .msl(&msl::HEATMAP_ROW_BUFFER)
        .glsl(&glsl::HEATMAP_ROW_BUFFER),
};

/// [`HEATMAP`], drawing each kernel as an instanced 3 by 3 grid whose
/// per-vertex `extrude` coordinates curve over the globe, reading each
/// point's position, feature row and ground height per instance from the
/// bucket's quad buffers.
pub static HEATMAP_GRID: Program = Program {
    name: "HeatmapGridShader",
    buffers: &[
        ProgramBuffer::storage::<HeatmapDrawableUBO>("drawableVector", Stages::Vertex),
        ProgramBuffer::uniform::<HeatmapEvaluatedPropsUBO>("props", 0, Stages::Both),
    ],
    paint_params: None,
    projection: Projection::PerDraw,
    clip_layer_depth: false,
    attributes: &[EXTRUDE],
    instance_attributes: ATTRIBUTES,
    textures: &[FEATURE_ROWS_TEXTURE],
    properties: &[],
    defines: &["FEATURE_ROWS", "ROW_INLINE"],
    sources: Sources::NONE
        .wgsl(&wgsl::HEATMAP_GRID)
        .msl(&msl::HEATMAP_GRID)
        .glsl(&glsl::HEATMAP_GRID)
        .glsl_es(&glsl::HEATMAP_GRID_ES),
};

/// [`HEATMAP_GRID`], reading the rows from a storage buffer, on a device
/// that binds vertex buffers.
pub static HEATMAP_GRID_ROW_BUFFER: Program = Program {
    name: "HeatmapGridRowBufferShader",
    buffers: &[
        ProgramBuffer::storage::<HeatmapDrawableUBO>("drawableVector", Stages::Vertex),
        ProgramBuffer::uniform::<HeatmapEvaluatedPropsUBO>("props", 0, Stages::Both),
        feature_rows_buffer(0),
    ],
    paint_params: None,
    projection: Projection::PerDraw,
    clip_layer_depth: false,
    attributes: &[EXTRUDE],
    instance_attributes: ATTRIBUTES,
    textures: &[],
    properties: &[],
    defines: &["FEATURE_ROWS", "ROW_INLINE"],
    // No GL ES, whose vertex stages read no storage buffers.
    sources: Sources::NONE
        .wgsl(&wgsl::HEATMAP_GRID_ROW_BUFFER)
        .msl(&msl::HEATMAP_GRID_ROW_BUFFER)
        .glsl(&glsl::HEATMAP_GRID_ROW_BUFFER),
};

pub static HEATMAP_TEXTURE: Program = Program {
    name: "HeatmapTextureShader",
    buffers: &[ProgramBuffer::uniform::<HeatmapTexturePropsUBO>("ubo", 0, Stages::Both)],
    paint_params: Some(Stages::Vertex),
    projection: Projection::None,
    clip_layer_depth: false,
    attributes: &[POS],
    instance_attributes: &[],
    textures: &[IMAGE, ProgramTexture::new("color_ramp", Stages::Fragment)],
    properties: &[],
    defines: &[],
    sources: Sources::NONE
        .wgsl(&wgsl::HEATMAP_TEXTURE)
        .msl(&msl::HEATMAP_TEXTURE)
        .glsl(&glsl::HEATMAP_TEXTURE)
        .glsl_es(&glsl::HEATMAP_TEXTURE_ES),
};
