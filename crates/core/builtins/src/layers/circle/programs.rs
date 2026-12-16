//! The circles' program.

use mln_engine::draw::POS;
use mln_engine::draw::ground::{GROUND_DEPTH, GROUND_HEIGHT};
use mln_engine::draw::rows::{FEATURE, FEATURE_ROWS_TEXTURE, feature_rows_buffer};
use mln_gfx::shaders::program::{Attribute, Program, ProgramBuffer, ProgramTexture, Projection, Stages};
use mln_gfx::shaders::source::Sources;

use super::ubo::{CircleDrawableUBO, CircleEvaluatedPropsUBO};
use super::{glsl, msl, wgsl};
use crate::layers::point_grid::EXTRUDE;

const BUFFERS: &[ProgramBuffer] = &[
    ProgramBuffer::storage::<CircleDrawableUBO>("drawableVector", Stages::Vertex),
    ProgramBuffer::uniform::<CircleEvaluatedPropsUBO>("props", 0, Stages::Both),
];

const ROW_BUFFER_BUFFERS: &[ProgramBuffer] = &[
    ProgramBuffer::storage::<CircleDrawableUBO>("drawableVector", Stages::Vertex),
    ProgramBuffer::uniform::<CircleEvaluatedPropsUBO>("props", 0, Stages::Both),
    feature_rows_buffer(0),
];

/// The attributes of the circles' programs: a vertex's position, and, where
/// a draw reads rows, its feature's row.
const ATTRIBUTES: &[Attribute] = &[POS, FEATURE, GROUND_HEIGHT];

const TEXTURES: &[ProgramTexture] = &[FEATURE_ROWS_TEXTURE, GROUND_DEPTH];

const ROW_BUFFER_TEXTURES: &[ProgramTexture] = &[ProgramTexture::UNUSED, GROUND_DEPTH];

/// The circles' program. A draw reads each paint value from the layer's
/// block, or, where it varies by feature, from the row of its vertex's
/// feature, as its key's row layout says, or from its own row in its block,
/// where every feature of its tile has the same values (`ROW_INLINE`). It
/// reads the features' rows from a texture, of a texel per four words.
pub static CIRCLE: Program = Program {
    name: "CircleShader",
    buffers: BUFFERS,
    paint_params: Some(Stages::Vertex),
    projection: Projection::PerDraw,
    clip_layer_depth: true,
    attributes: ATTRIBUTES,
    instance_attributes: &[],
    textures: TEXTURES,
    properties: &[],
    defines: &["FEATURE_ROWS", "ROW_INLINE"],
    sources: Sources::NONE.wgsl(&wgsl::CIRCLE).msl(&msl::CIRCLE).glsl(&glsl::CIRCLE).glsl_es(&glsl::CIRCLE_ES),
};

/// [`CIRCLE`], reading the rows from a storage buffer, on a device that
/// binds vertex buffers.
pub static CIRCLE_ROW_BUFFER: Program = Program {
    name: "CircleRowBufferShader",
    buffers: ROW_BUFFER_BUFFERS,
    paint_params: Some(Stages::Vertex),
    projection: Projection::PerDraw,
    clip_layer_depth: true,
    attributes: ATTRIBUTES,
    instance_attributes: &[],
    textures: ROW_BUFFER_TEXTURES,
    properties: &[],
    defines: &["FEATURE_ROWS", "ROW_INLINE"],
    // No GL ES, whose vertex stages read no storage buffers.
    sources: Sources::NONE.wgsl(&wgsl::CIRCLE_ROW_BUFFER).msl(&msl::CIRCLE_ROW_BUFFER).glsl(&glsl::CIRCLE_ROW_BUFFER),
};

/// [`CIRCLE`], drawing each circle as an instanced 3 by 3 grid whose
/// per-vertex `extrude` coordinates curve over the globe, reading each
/// point's position, feature row and ground height per instance from the
/// bucket's quad buffers.
pub static CIRCLE_GRID: Program = Program {
    name: "CircleGridShader",
    buffers: BUFFERS,
    paint_params: Some(Stages::Vertex),
    projection: Projection::PerDraw,
    clip_layer_depth: true,
    attributes: &[EXTRUDE],
    instance_attributes: ATTRIBUTES,
    textures: TEXTURES,
    properties: &[],
    defines: &["FEATURE_ROWS", "ROW_INLINE"],
    sources: Sources::NONE
        .wgsl(&wgsl::CIRCLE_GRID)
        .msl(&msl::CIRCLE_GRID)
        .glsl(&glsl::CIRCLE_GRID)
        .glsl_es(&glsl::CIRCLE_GRID_ES),
};

/// [`CIRCLE_GRID`], reading the rows from a storage buffer, on a device
/// that binds vertex buffers.
pub static CIRCLE_GRID_ROW_BUFFER: Program = Program {
    name: "CircleGridRowBufferShader",
    buffers: ROW_BUFFER_BUFFERS,
    paint_params: Some(Stages::Vertex),
    projection: Projection::PerDraw,
    clip_layer_depth: true,
    attributes: &[EXTRUDE],
    instance_attributes: ATTRIBUTES,
    textures: ROW_BUFFER_TEXTURES,
    properties: &[],
    defines: &["FEATURE_ROWS", "ROW_INLINE"],
    // No GL ES, whose vertex stages read no storage buffers.
    sources: Sources::NONE
        .wgsl(&wgsl::CIRCLE_GRID_ROW_BUFFER)
        .msl(&msl::CIRCLE_GRID_ROW_BUFFER)
        .glsl(&glsl::CIRCLE_GRID_ROW_BUFFER),
};
