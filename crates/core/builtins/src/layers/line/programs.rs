//! The lines' programs.
//!
//! A draw reads each paint value from the layer's block, or, where it varies
//! by feature, from the row of its vertex's feature, at the offset its key's
//! row layout gives, or from the draw's own row where every feature of the
//! tile has the same values (`ROW_INLINE`, plain and gradient lines). Each
//! program reads the rows
//! from a texture, of a texel per four words, and has a twin,
//! `*_ROW_BUFFER`, that reads them from a storage buffer, on a device that
//! binds vertex buffers.

use mln_engine::draw::rows::{FEATURE, FEATURE_ROWS_TEXTURE, feature_rows_buffer};
use mln_gfx::gfx_types::AttributeDataType::{Byte2, Float2, Short2, UByte4};
use mln_gfx::shaders::block::UniformBlock;
use mln_gfx::shaders::program::{Attribute, Define, Program, ProgramBuffer, ProgramTexture, Projection, Stages};
use mln_gfx::shaders::source::Sources;

use super::ubo::{
    LineDrawableUBO, LineDrawableUnionUBO, LineEvaluatedPropsUBO, LineGradientDrawableUBO, LinePatternDrawableUBO,
    LinePatternTilePropsUBO, LineSDFDrawableUBO, LineSDFTilePropsUBO, LineTilePropsUnionUBO,
};
use super::{glsl, msl, wgsl};
use crate::shaders::IMAGE;

/// The define of the line programs' variants that clip to their tile.
pub(crate) const TILE_CLIP: Define = LINE.define("TILE_CLIP");

/// A vertex's position, doubled, with its round and up flags in the low
/// bits.
/// A line program's buffer of draws, of `T`s: the draws of a layer's line
/// programs write one buffer of draws and one of tiles.
const fn line_drawable<T: UniformBlock>() -> ProgramBuffer {
    ProgramBuffer::union_storage::<T, LineDrawableUnionUBO>("drawableVector", Stages::Vertex)
}

/// A line program's buffer of tiles, of `T`s.
const fn line_tile_props<T: UniformBlock>() -> ProgramBuffer {
    ProgramBuffer::union_storage::<T, LineTilePropsUnionUBO>("tilePropsVector", Stages::Fragment)
}

const LINE_PROPS: ProgramBuffer = ProgramBuffer::uniform::<LineEvaluatedPropsUBO>("props", 0, Stages::Both);

/// The storage buffer of the rows, in the programs that read them from one.
const LINE_ROWS: ProgramBuffer = feature_rows_buffer(0);

/// A vertex's position, doubled, with its round and up flags in the low
/// bits.
const LINE_POS_NORMAL: Attribute = Attribute::new("pos_normal", Short2);

/// A vertex's extrusion and distance along the line.
const LINE_DATA: Attribute = Attribute::new("data", UByte4);

/// The direction `line-offset` moves a vertex in.
const LINE_OFFSET_NORMAL: Attribute = Attribute::new("offset_normal", Byte2);

/// The attributes of the lines' programs: a vertex's position, extrusion
/// and offset, and, where a draw reads rows, its feature's row.
const ATTRIBUTES: &[Attribute] = &[LINE_POS_NORMAL, LINE_DATA, LINE_OFFSET_NORMAL, FEATURE];

/// A vertex's progress along its clipped line, and the row of the tile's
/// color ramp that covers the clipped line.
const LINE_PROGRESS: Attribute = Attribute::new("progress", Float2);

/// The attributes of the gradients' programs: [`ATTRIBUTES`], and a
/// vertex's progress along its clipped line.
const GRADIENT_ATTRIBUTES: &[Attribute] = &[LINE_POS_NORMAL, LINE_DATA, LINE_OFFSET_NORMAL, LINE_PROGRESS, FEATURE];

/// The dash pattern of a gradient with dashes, which its image, the
/// gradient's ramp, leaves the next slot to.
const IMAGE_DASH: ProgramTexture = ProgramTexture::new("image_dash", Stages::Fragment);

pub static LINE: Program = Program {
    name: "LineShader",
    buffers: &[line_drawable::<LineDrawableUBO>(), LINE_PROPS],
    paint_params: Some(Stages::Both),
    projection: Projection::PerDraw,
    clip_layer_depth: true,
    attributes: ATTRIBUTES,
    instance_attributes: &[],
    textures: &[FEATURE_ROWS_TEXTURE],
    properties: &[],
    defines: &["FEATURE_ROWS", "ROW_INLINE", "PER_FEATURE", "FEATURE_STREAM", "TILE_CLIP"],
    sources: Sources::NONE.wgsl(&wgsl::LINE).msl(&msl::LINE).glsl(&glsl::LINE).glsl_es(&glsl::LINE_ES),
};

/// [`LINE`], reading the rows from a storage buffer.
pub static LINE_ROW_BUFFER: Program = Program {
    name: "LineRowBufferShader",
    buffers: &[line_drawable::<LineDrawableUBO>(), LINE_PROPS, LINE_ROWS],
    paint_params: Some(Stages::Both),
    projection: Projection::PerDraw,
    clip_layer_depth: true,
    attributes: ATTRIBUTES,
    instance_attributes: &[],
    textures: &[],
    properties: &[],
    defines: &["FEATURE_ROWS", "ROW_INLINE", "PER_FEATURE", "FEATURE_STREAM", "TILE_CLIP"],
    // No GL ES, whose vertex stages read no storage buffers.
    sources: Sources::NONE.wgsl(&wgsl::LINE_ROW_BUFFER).msl(&msl::LINE_ROW_BUFFER).glsl(&glsl::LINE_ROW_BUFFER),
};

pub static LINE_GRADIENT: Program = Program {
    name: "LineGradientShader",
    buffers: &[line_drawable::<LineGradientDrawableUBO>(), LINE_PROPS],
    paint_params: Some(Stages::Both),
    projection: Projection::PerDraw,
    clip_layer_depth: true,
    attributes: GRADIENT_ATTRIBUTES,
    instance_attributes: &[],
    textures: &[FEATURE_ROWS_TEXTURE, IMAGE],
    properties: &[],
    defines: &["FEATURE_ROWS", "ROW_INLINE", "PER_FEATURE", "FEATURE_STREAM", "TILE_CLIP"],
    sources: Sources::NONE
        .wgsl(&wgsl::LINE_GRADIENT)
        .msl(&msl::LINE_GRADIENT)
        .glsl(&glsl::LINE_GRADIENT)
        .glsl_es(&glsl::LINE_GRADIENT_ES),
};

/// [`LINE_GRADIENT`], reading the rows from a storage buffer.
pub static LINE_GRADIENT_ROW_BUFFER: Program = Program {
    name: "LineGradientRowBufferShader",
    buffers: &[line_drawable::<LineGradientDrawableUBO>(), LINE_PROPS, LINE_ROWS],
    paint_params: Some(Stages::Both),
    projection: Projection::PerDraw,
    clip_layer_depth: true,
    attributes: GRADIENT_ATTRIBUTES,
    instance_attributes: &[],
    textures: &[ProgramTexture::UNUSED, IMAGE],
    properties: &[],
    defines: &["FEATURE_ROWS", "ROW_INLINE", "PER_FEATURE", "FEATURE_STREAM", "TILE_CLIP"],
    sources: Sources::NONE
        .wgsl(&wgsl::LINE_GRADIENT_ROW_BUFFER)
        .msl(&msl::LINE_GRADIENT_ROW_BUFFER)
        .glsl(&glsl::LINE_GRADIENT_ROW_BUFFER),
};

pub static LINE_PATTERN: Program = Program {
    name: "LinePatternShader",
    buffers: &[line_drawable::<LinePatternDrawableUBO>(), line_tile_props::<LinePatternTilePropsUBO>(), LINE_PROPS],
    paint_params: Some(Stages::Both),
    projection: Projection::PerDraw,
    clip_layer_depth: true,
    attributes: ATTRIBUTES,
    instance_attributes: &[],
    textures: &[FEATURE_ROWS_TEXTURE, IMAGE],
    properties: &[],
    defines: &["FEATURE_ROWS", "ROW_INLINE", "PER_FEATURE", "FEATURE_STREAM", "TILE_CLIP"],
    sources: Sources::NONE
        .wgsl(&wgsl::LINE_PATTERN)
        .msl(&msl::LINE_PATTERN)
        .glsl(&glsl::LINE_PATTERN)
        .glsl_es(&glsl::LINE_PATTERN_ES),
};

/// [`LINE_PATTERN`], reading the rows from a storage buffer.
pub static LINE_PATTERN_ROW_BUFFER: Program = Program {
    name: "LinePatternRowBufferShader",
    buffers: &[
        line_drawable::<LinePatternDrawableUBO>(),
        line_tile_props::<LinePatternTilePropsUBO>(),
        LINE_PROPS,
        LINE_ROWS,
    ],
    paint_params: Some(Stages::Both),
    projection: Projection::PerDraw,
    clip_layer_depth: true,
    attributes: ATTRIBUTES,
    instance_attributes: &[],
    textures: &[ProgramTexture::UNUSED, IMAGE],
    properties: &[],
    defines: &["FEATURE_ROWS", "ROW_INLINE", "PER_FEATURE", "FEATURE_STREAM", "TILE_CLIP"],
    sources: Sources::NONE
        .wgsl(&wgsl::LINE_PATTERN_ROW_BUFFER)
        .msl(&msl::LINE_PATTERN_ROW_BUFFER)
        .glsl(&glsl::LINE_PATTERN_ROW_BUFFER),
};

pub static LINE_SDF: Program = Program {
    name: "LineSDFShader",
    buffers: &[line_drawable::<LineSDFDrawableUBO>(), line_tile_props::<LineSDFTilePropsUBO>(), LINE_PROPS],
    paint_params: Some(Stages::Both),
    projection: Projection::PerDraw,
    clip_layer_depth: true,
    attributes: ATTRIBUTES,
    instance_attributes: &[],
    textures: &[FEATURE_ROWS_TEXTURE, IMAGE],
    properties: &[],
    defines: &["FEATURE_ROWS", "ROW_INLINE", "PER_FEATURE", "FEATURE_STREAM", "TILE_CLIP"],
    sources: Sources::NONE.wgsl(&wgsl::LINE_SDF).msl(&msl::LINE_SDF).glsl(&glsl::LINE_SDF).glsl_es(&glsl::LINE_SDF_ES),
};

/// [`LINE_SDF`], reading the rows from a storage buffer.
pub static LINE_SDF_ROW_BUFFER: Program = Program {
    name: "LineSDFRowBufferShader",
    buffers: &[line_drawable::<LineSDFDrawableUBO>(), line_tile_props::<LineSDFTilePropsUBO>(), LINE_PROPS, LINE_ROWS],
    paint_params: Some(Stages::Both),
    projection: Projection::PerDraw,
    clip_layer_depth: true,
    attributes: ATTRIBUTES,
    instance_attributes: &[],
    textures: &[ProgramTexture::UNUSED, IMAGE],
    properties: &[],
    defines: &["FEATURE_ROWS", "ROW_INLINE", "PER_FEATURE", "FEATURE_STREAM", "TILE_CLIP"],
    sources: Sources::NONE
        .wgsl(&wgsl::LINE_SDF_ROW_BUFFER)
        .msl(&msl::LINE_SDF_ROW_BUFFER)
        .glsl(&glsl::LINE_SDF_ROW_BUFFER),
};

pub static LINE_GRADIENT_SDF: Program = Program {
    name: "LineGradientSDFShader",
    buffers: &[line_drawable::<LineSDFDrawableUBO>(), line_tile_props::<LineSDFTilePropsUBO>(), LINE_PROPS],
    paint_params: Some(Stages::Both),
    projection: Projection::PerDraw,
    clip_layer_depth: true,
    attributes: GRADIENT_ATTRIBUTES,
    instance_attributes: &[],
    textures: &[FEATURE_ROWS_TEXTURE, IMAGE, IMAGE_DASH],
    properties: &[],
    defines: &["FEATURE_ROWS", "ROW_INLINE", "PER_FEATURE", "FEATURE_STREAM", "TILE_CLIP"],
    sources: Sources::NONE
        .wgsl(&wgsl::LINE_GRADIENT_SDF)
        .msl(&msl::LINE_GRADIENT_SDF)
        .glsl(&glsl::LINE_GRADIENT_SDF)
        .glsl_es(&glsl::LINE_GRADIENT_SDF_ES),
};

/// [`LINE_GRADIENT_SDF`], reading the rows from a storage buffer.
pub static LINE_GRADIENT_SDF_ROW_BUFFER: Program = Program {
    name: "LineGradientSDFRowBufferShader",
    buffers: &[line_drawable::<LineSDFDrawableUBO>(), line_tile_props::<LineSDFTilePropsUBO>(), LINE_PROPS, LINE_ROWS],
    paint_params: Some(Stages::Both),
    projection: Projection::PerDraw,
    clip_layer_depth: true,
    attributes: GRADIENT_ATTRIBUTES,
    instance_attributes: &[],
    textures: &[ProgramTexture::UNUSED, IMAGE, IMAGE_DASH],
    properties: &[],
    defines: &["FEATURE_ROWS", "ROW_INLINE", "PER_FEATURE", "FEATURE_STREAM", "TILE_CLIP"],
    sources: Sources::NONE
        .wgsl(&wgsl::LINE_GRADIENT_SDF_ROW_BUFFER)
        .msl(&msl::LINE_GRADIENT_SDF_ROW_BUFFER)
        .glsl(&glsl::LINE_GRADIENT_SDF_ROW_BUFFER),
};
