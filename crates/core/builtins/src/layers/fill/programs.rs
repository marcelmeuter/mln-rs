//! The fills' programs.
//!
//! A draw reads each paint value from the layer's block, or, where it varies
//! by feature, from the row of its vertex's (or instance's) feature, at the
//! offset its key's row layout gives ([`mln_engine::draw::rows`]). A program reads the rows from a texture, and its
//! `_ROW_BUFFER` twin from a storage buffer, on a device that binds vertex
//! buffers.

use mln_engine::draw::POS;
use mln_engine::draw::rows::{FEATURE, FEATURE_ROWS_TEXTURE, feature_rows_buffer};
use mln_gfx::gfx_types::AttributeDataType::{Short2, Short4};
use mln_gfx::shaders::program::{
    Attribute, Define, Program, ProgramBuffer, ProgramTexture, Projection, Stages, Variants, VertexWord,
};
use mln_gfx::shaders::source::Sources;

use super::ubo::{
    FillDrawableUBO, FillDrawableUnionUBO, FillEvaluatedPropsUBO, FillOutlineDrawableUBO, FillPatternDrawableUBO,
    FillPatternTilePropsUBO, FillTilePropsUnionUBO,
};
use super::{glsl, msl, wgsl};
use crate::shaders::IMAGE;

/// The define of the variants whose fills round their corners: they read
/// how each vertex moves with the corner distance (`FillArcVertex`), and
/// the others leave the vertices where they are.
pub const ROUNDED_CORNERS_DEFINE: &str = "ROUNDED_CORNERS";

/// The define of the pulled outlines whose bucket's vertices hold their
/// features' rows (`FillRowVertex`), two words each rather than one.
pub const FEATURE_WORD_DEFINE: &str = "FEATURE_WORD";
/// The define of the fill programs' variants that clip to their tile.
pub(crate) const TILE_CLIP: Define = FILL.define("TILE_CLIP");

/// The fills' buffers: the draws of a layer's fill programs write one buffer
/// of draws and one of tiles. The tiles' buffer takes the uniform block's
/// slot 0. The fragment stages read the uniform block's values that don't
/// vary by feature, and the patterns' vertex stages its crossfade.
const FILL_PROPS: ProgramBuffer = ProgramBuffer::uniform::<FillEvaluatedPropsUBO>("props", 1, Stages::Fragment);

const FILL_PATTERN_PROPS: ProgramBuffer = ProgramBuffer { stages: Stages::Both, ..FILL_PROPS };

const FILL_BUFFERS: &[ProgramBuffer] = &[
    ProgramBuffer::union_storage::<FillDrawableUBO, FillDrawableUnionUBO>("drawableVector", Stages::Vertex),
    FILL_PROPS,
];

const FILL_ROW_BUFFER_BUFFERS: &[ProgramBuffer] = &[FILL_BUFFERS[0], FILL_BUFFERS[1], feature_rows_buffer(0)];

const FILL_OUTLINE_BUFFERS: &[ProgramBuffer] = &[
    ProgramBuffer::union_storage::<FillOutlineDrawableUBO, FillDrawableUnionUBO>("drawableVector", Stages::Vertex),
    FILL_PROPS,
];

const FILL_OUTLINE_ROW_BUFFER_BUFFERS: &[ProgramBuffer] =
    &[FILL_OUTLINE_BUFFERS[0], FILL_OUTLINE_BUFFERS[1], feature_rows_buffer(0)];

const FILL_PATTERN_BUFFERS: &[ProgramBuffer] = &[
    ProgramBuffer::union_storage::<FillPatternDrawableUBO, FillDrawableUnionUBO>("drawableVector", Stages::Vertex),
    ProgramBuffer::union_storage::<FillPatternTilePropsUBO, FillTilePropsUnionUBO>("tilePropsVector", Stages::Both),
    FILL_PATTERN_PROPS,
];

const FILL_PATTERN_ROW_BUFFER_BUFFERS: &[ProgramBuffer] =
    &[FILL_PATTERN_BUFFERS[0], FILL_PATTERN_BUFFERS[1], FILL_PATTERN_BUFFERS[2], feature_rows_buffer(0)];

/// An outline instance's vertex, and where its segment of the outline ends.
const FILL_OUTLINE_POS: Attribute = Attribute::new("outline_pos", Short2);

const FILL_OUTLINE_END: Attribute = Attribute::new("outline_end", Short2);

/// How a vertex moves with the corner distance (`FillArcVertex`).
const FILL_ARC: Attribute = Attribute::new("arc", Short4).only_in(Variants::Defined(ROUNDED_CORNERS_DEFINE));

/// How an outline instance's vertex and its segment's end move with the
/// corner distance.
const FILL_OUTLINE_POS_ARC: Attribute =
    Attribute::new("outline_pos_arc", Short4).only_in(Variants::Defined(ROUNDED_CORNERS_DEFINE));

const FILL_OUTLINE_END_ARC: Attribute =
    Attribute::new("outline_end_arc", Short4).only_in(Variants::Defined(ROUNDED_CORNERS_DEFINE));

/// The attributes of the fills, and of the outlines drawn as lines: a
/// vertex's position, its feature's row where a draw reads rows, and how it
/// moves with the corner distance where its fills round their corners.
const FILL_ATTRIBUTES: &[Attribute] = &[POS, FEATURE, FILL_ARC];

/// The instance attributes of the instanced outlines: a segment's feature's
/// row, its ends, and how they move with the corner distance.
const FILL_OUTLINE_INSTANCE_ATTRIBUTES: &[Attribute] =
    &[FEATURE, FILL_OUTLINE_POS, FILL_OUTLINE_END, FILL_OUTLINE_POS_ARC, FILL_OUTLINE_END_ARC];

/// The textures of the programs without a pattern, and of those with one:
/// the rows first, so that they take the same slot in each.
const FILL_TEXTURES: &[ProgramTexture] = &[FEATURE_ROWS_TEXTURE];

const FILL_PATTERN_TEXTURES: &[ProgramTexture] = &[FEATURE_ROWS_TEXTURE, IMAGE];

/// [`FILL_PATTERN_TEXTURES`] of a program that reads the rows from a
/// storage buffer.
const FILL_PATTERN_ROW_BUFFER_TEXTURES: &[ProgramTexture] = &[ProgramTexture::UNUSED, IMAGE];

pub static FILL: Program = Program {
    name: "FillShader",
    buffers: FILL_BUFFERS,
    paint_params: None,
    projection: Projection::PerDraw,
    clip_layer_depth: true,
    attributes: FILL_ATTRIBUTES,
    instance_attributes: &[],
    textures: FILL_TEXTURES,
    properties: &[],
    defines: &["FEATURE_ROWS", "FEATURE_WORD", "ROUNDED_CORNERS", "TILE_CLIP"],
    sources: Sources::NONE.wgsl(&wgsl::FILL).msl(&msl::FILL).glsl(&glsl::FILL).glsl_es(&glsl::FILL_ES),
};

/// [`FILL`], reading the rows from a storage buffer.
pub static FILL_ROW_BUFFER: Program = Program {
    name: "FillRowBufferShader",
    buffers: FILL_ROW_BUFFER_BUFFERS,
    textures: &[],
    // No GL ES, whose vertex stages read no storage buffers.
    sources: Sources::NONE.wgsl(&wgsl::FILL_ROW_BUFFER).msl(&msl::FILL_ROW_BUFFER).glsl(&glsl::FILL_ROW_BUFFER),
    paint_params: None,
    projection: Projection::PerDraw,
    clip_layer_depth: true,
    attributes: FILL_ATTRIBUTES,
    instance_attributes: &[],
    properties: &[],
    defines: &["FEATURE_ROWS", "FEATURE_WORD", "ROUNDED_CORNERS", "TILE_CLIP"],
};

pub static FILL_OUTLINE: Program = Program {
    name: "FillOutlineShader",
    buffers: FILL_OUTLINE_BUFFERS,
    paint_params: Some(Stages::Vertex),
    projection: Projection::PerDraw,
    clip_layer_depth: true,
    attributes: FILL_ATTRIBUTES,
    instance_attributes: &[],
    textures: FILL_TEXTURES,
    properties: &[],
    defines: &["FEATURE_ROWS", "FEATURE_WORD", "ROUNDED_CORNERS", "TILE_CLIP"],
    // No MSL: Metal draws no lines wider than 1 px, so it draws every
    // outline as quads.
    sources: Sources::NONE.wgsl(&wgsl::FILL_OUTLINE).glsl(&glsl::FILL_OUTLINE).glsl_es(&glsl::FILL_OUTLINE_ES),
};

/// [`FILL_OUTLINE`], reading the rows from a storage buffer.
pub static FILL_OUTLINE_ROW_BUFFER: Program = Program {
    name: "FillOutlineRowBufferShader",
    buffers: FILL_OUTLINE_ROW_BUFFER_BUFFERS,
    textures: &[],
    sources: Sources::NONE.wgsl(&wgsl::FILL_OUTLINE_ROW_BUFFER).glsl(&glsl::FILL_OUTLINE_ROW_BUFFER),
    paint_params: Some(Stages::Vertex),
    projection: Projection::PerDraw,
    clip_layer_depth: true,
    attributes: FILL_ATTRIBUTES,
    instance_attributes: &[],
    properties: &[],
    defines: &["FEATURE_ROWS", "FEATURE_WORD", "ROUNDED_CORNERS", "TILE_CLIP"],
};

pub static FILL_PATTERN: Program = Program {
    name: "FillPatternShader",
    buffers: FILL_PATTERN_BUFFERS,
    paint_params: None,
    projection: Projection::PerDraw,
    clip_layer_depth: true,
    attributes: FILL_ATTRIBUTES,
    instance_attributes: &[],
    textures: FILL_PATTERN_TEXTURES,
    properties: &[],
    defines: &["FEATURE_ROWS", "FEATURE_WORD", "ROUNDED_CORNERS", "TILE_CLIP"],
    sources: Sources::NONE
        .wgsl(&wgsl::FILL_PATTERN)
        .msl(&msl::FILL_PATTERN)
        .glsl(&glsl::FILL_PATTERN)
        .glsl_es(&glsl::FILL_PATTERN_ES),
};

/// [`FILL_PATTERN`], reading the rows from a storage buffer.
pub static FILL_PATTERN_ROW_BUFFER: Program = Program {
    name: "FillPatternRowBufferShader",
    buffers: FILL_PATTERN_ROW_BUFFER_BUFFERS,
    textures: FILL_PATTERN_ROW_BUFFER_TEXTURES,
    sources: Sources::NONE
        .wgsl(&wgsl::FILL_PATTERN_ROW_BUFFER)
        .msl(&msl::FILL_PATTERN_ROW_BUFFER)
        .glsl(&glsl::FILL_PATTERN_ROW_BUFFER),
    paint_params: None,
    projection: Projection::PerDraw,
    clip_layer_depth: true,
    attributes: FILL_ATTRIBUTES,
    instance_attributes: &[],
    properties: &[],
    defines: &["FEATURE_ROWS", "FEATURE_WORD", "ROUNDED_CORNERS", "TILE_CLIP"],
};

pub static FILL_OUTLINE_PATTERN: Program = Program {
    name: "FillOutlinePatternShader",
    buffers: FILL_PATTERN_BUFFERS,
    paint_params: Some(Stages::Vertex),
    projection: Projection::PerDraw,
    clip_layer_depth: true,
    attributes: FILL_ATTRIBUTES,
    instance_attributes: &[],
    textures: FILL_PATTERN_TEXTURES,
    properties: &[],
    defines: &["FEATURE_ROWS", "FEATURE_WORD", "ROUNDED_CORNERS", "TILE_CLIP"],
    // No MSL, as for `FILL_OUTLINE`.
    sources: Sources::NONE
        .wgsl(&wgsl::FILL_OUTLINE_PATTERN)
        .glsl(&glsl::FILL_OUTLINE_PATTERN)
        .glsl_es(&glsl::FILL_OUTLINE_PATTERN_ES),
};

/// [`FILL_OUTLINE_PATTERN`], reading the rows from a storage buffer.
pub static FILL_OUTLINE_PATTERN_ROW_BUFFER: Program = Program {
    name: "FillOutlinePatternRowBufferShader",
    buffers: FILL_PATTERN_ROW_BUFFER_BUFFERS,
    textures: FILL_PATTERN_ROW_BUFFER_TEXTURES,
    sources: Sources::NONE.wgsl(&wgsl::FILL_OUTLINE_PATTERN_ROW_BUFFER).glsl(&glsl::FILL_OUTLINE_PATTERN_ROW_BUFFER),
    paint_params: Some(Stages::Vertex),
    projection: Projection::PerDraw,
    clip_layer_depth: true,
    attributes: FILL_ATTRIBUTES,
    instance_attributes: &[],
    properties: &[],
    defines: &["FEATURE_ROWS", "FEATURE_WORD", "ROUNDED_CORNERS", "TILE_CLIP"],
};

pub static FILL_OUTLINE_INSTANCED: Program = Program {
    name: "FillOutlineInstancedShader",
    buffers: FILL_OUTLINE_BUFFERS,
    paint_params: Some(Stages::Vertex),
    projection: Projection::PerDraw,
    clip_layer_depth: true,
    attributes: &[POS],
    instance_attributes: FILL_OUTLINE_INSTANCE_ATTRIBUTES,
    textures: FILL_TEXTURES,
    properties: &[],
    defines: &["FEATURE_ROWS", "FEATURE_WORD", "ROUNDED_CORNERS", "TILE_CLIP"],
    sources: Sources::NONE
        .wgsl(&wgsl::FILL_OUTLINE_INSTANCED)
        .msl(&msl::FILL_OUTLINE_INSTANCED)
        .glsl(&glsl::FILL_OUTLINE_INSTANCED)
        .glsl_es(&glsl::FILL_OUTLINE_INSTANCED_ES),
};

/// [`FILL_OUTLINE_INSTANCED`], reading the rows from a storage buffer.
pub static FILL_OUTLINE_INSTANCED_ROW_BUFFER: Program = Program {
    name: "FillOutlineInstancedRowBufferShader",
    buffers: FILL_OUTLINE_ROW_BUFFER_BUFFERS,
    textures: &[],
    sources: Sources::NONE
        .wgsl(&wgsl::FILL_OUTLINE_INSTANCED_ROW_BUFFER)
        .msl(&msl::FILL_OUTLINE_INSTANCED_ROW_BUFFER)
        .glsl(&glsl::FILL_OUTLINE_INSTANCED_ROW_BUFFER),
    paint_params: Some(Stages::Vertex),
    projection: Projection::PerDraw,
    clip_layer_depth: true,
    attributes: &[POS],
    instance_attributes: FILL_OUTLINE_INSTANCE_ATTRIBUTES,
    properties: &[],
    defines: &["FEATURE_ROWS", "FEATURE_WORD", "ROUNDED_CORNERS", "TILE_CLIP"],
};

/// The outlines of [`FILL_OUTLINE_INSTANCED`] as quads without vertex
/// attributes: a vertex reads its segment's ends, with its start's feature's
/// row, from storage buffers, by its index, and the rows from a storage
/// buffer. A bucket whose fills round their corners draws its outlines as
/// instances. It exists only where a device binds vertex buffers, so it
/// reads the rows from a buffer alone.
pub static FILL_OUTLINE_PULLED: Program = Program {
    name: "FillOutlinePulledShader",
    buffers: &[
        FILL_OUTLINE_BUFFERS[0],
        FILL_PROPS,
        ProgramBuffer::vertices("outlineVertices", 0, VertexWord::Uint),
        ProgramBuffer::vertices("outlineEnds", 1, VertexWord::Uint),
        feature_rows_buffer(2),
    ],
    paint_params: Some(Stages::Vertex),
    projection: Projection::PerDraw,
    clip_layer_depth: true,
    attributes: &[],
    instance_attributes: &[],
    textures: &[],
    properties: &[],
    defines: &["FEATURE_ROWS", "FEATURE_WORD", "ROUNDED_CORNERS", "TILE_CLIP"],
    // No GL ES, whose vertex stages read no storage buffers.
    sources: Sources::NONE
        .wgsl(&wgsl::FILL_OUTLINE_PULLED)
        .msl(&msl::FILL_OUTLINE_PULLED)
        .glsl(&glsl::FILL_OUTLINE_PULLED),
};

pub static FILL_OUTLINE_PATTERN_INSTANCED: Program = Program {
    name: "FillOutlinePatternInstancedShader",
    buffers: FILL_PATTERN_BUFFERS,
    paint_params: Some(Stages::Vertex),
    projection: Projection::PerDraw,
    clip_layer_depth: true,
    attributes: &[POS],
    instance_attributes: FILL_OUTLINE_INSTANCE_ATTRIBUTES,
    textures: FILL_PATTERN_TEXTURES,
    properties: &[],
    defines: &["FEATURE_ROWS", "FEATURE_WORD", "ROUNDED_CORNERS", "TILE_CLIP"],
    sources: Sources::NONE
        .wgsl(&wgsl::FILL_OUTLINE_PATTERN_INSTANCED)
        .msl(&msl::FILL_OUTLINE_PATTERN_INSTANCED)
        .glsl(&glsl::FILL_OUTLINE_PATTERN_INSTANCED)
        .glsl_es(&glsl::FILL_OUTLINE_PATTERN_INSTANCED_ES),
};

/// [`FILL_OUTLINE_PATTERN_INSTANCED`], reading the rows from a storage
/// buffer.
pub static FILL_OUTLINE_PATTERN_INSTANCED_ROW_BUFFER: Program = Program {
    name: "FillOutlinePatternInstancedRowBufferShader",
    buffers: FILL_PATTERN_ROW_BUFFER_BUFFERS,
    textures: FILL_PATTERN_ROW_BUFFER_TEXTURES,
    sources: Sources::NONE
        .wgsl(&wgsl::FILL_OUTLINE_PATTERN_INSTANCED_ROW_BUFFER)
        .msl(&msl::FILL_OUTLINE_PATTERN_INSTANCED_ROW_BUFFER)
        .glsl(&glsl::FILL_OUTLINE_PATTERN_INSTANCED_ROW_BUFFER),
    paint_params: Some(Stages::Vertex),
    projection: Projection::PerDraw,
    clip_layer_depth: true,
    attributes: &[POS],
    instance_attributes: FILL_OUTLINE_INSTANCE_ATTRIBUTES,
    properties: &[],
    defines: &["FEATURE_ROWS", "FEATURE_WORD", "ROUNDED_CORNERS", "TILE_CLIP"],
};
