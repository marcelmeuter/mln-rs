//! The symbols' programs.
//!
//! A draw reads each paint value from the layer's block, or, where it varies
//! by feature, from the row of its vertex's feature, at the offset its key's
//! row layout gives. Each program reads the rows
//! from a texture, of a texel per four words, and its `_ROW_BUFFER` twin
//! from a storage buffer, on a device that binds vertex buffers.

use mln_engine::draw::ground::GROUND_DEPTH;
use mln_engine::draw::rows::{FEATURE, FEATURE_ROWS_TEXTURE, feature_rows_buffer};
use mln_gfx::gfx_types::AttributeDataType::{Float, Float4, Short4, UShort2, UShort4};
use mln_gfx::shaders::program::{Attribute, Program, ProgramBuffer, ProgramTexture, Projection, Stages};
use mln_gfx::shaders::source::Sources;

use super::ubo::{SymbolDrawableUBO, SymbolEvaluatedPropsUBO};
use super::{glsl, msl, wgsl};

const SYMBOL_BUFFERS: &[ProgramBuffer] = &[
    ProgramBuffer::storage::<SymbolDrawableUBO>("drawableVector", Stages::Both),
    ProgramBuffer::uniform::<SymbolEvaluatedPropsUBO>("props", 1, Stages::Both),
];

/// [`SYMBOL_BUFFERS`] and the rows' storage buffer.
const SYMBOL_ROW_BUFFERS: &[ProgramBuffer] = &[SYMBOL_BUFFERS[0], SYMBOL_BUFFERS[1], feature_rows_buffer(0)];

const SYMBOL_POS_OFFSET: Attribute = Attribute::new("pos_offset", Short4);

const SYMBOL_DATA: Attribute = Attribute::new("data", UShort4);

const SYMBOL_PIXEL_OFFSET: Attribute = Attribute::new("pixeloffset", Short4);

const SYMBOL_PROJECTED_POS: Attribute = Attribute::new("projected_pos", Float4);

const SYMBOL_FADE_OPACITY: Attribute = Attribute::new("fade_opacity", Float);

/// The quad's origin in its atlas (`SymbolLayoutVertex::a4`).
const SYMBOL_TEX_ORIGIN: Attribute = Attribute::new("tex_origin", UShort2);

/// The symbol's `symbol-height-offset` (`SymbolLayoutVertex::a5`).
const SYMBOL_HEIGHT_OFFSET: Attribute = Attribute::new("height_offset", Float);

/// The attributes of the icons' and the SDF symbols' programs: a vertex's
/// layout, what placement lays out, and, where a draw reads rows, its
/// feature's row.
const SYMBOL_ATTRIBUTES: &[Attribute] = &[
    SYMBOL_POS_OFFSET,
    SYMBOL_DATA,
    SYMBOL_PIXEL_OFFSET,
    SYMBOL_PROJECTED_POS,
    SYMBOL_FADE_OPACITY,
    SYMBOL_TEX_ORIGIN,
    SYMBOL_HEIGHT_OFFSET,
    FEATURE,
];

/// [`SYMBOL_ATTRIBUTES`] but the pixel offset, which text with icons has
/// none of.
const SYMBOL_TEXT_AND_ICON_ATTRIBUTES: &[Attribute] = &[
    SYMBOL_POS_OFFSET,
    SYMBOL_DATA,
    SYMBOL_PROJECTED_POS,
    SYMBOL_FADE_OPACITY,
    SYMBOL_TEX_ORIGIN,
    SYMBOL_HEIGHT_OFFSET,
    FEATURE,
];

/// The glyphs' or icons' atlas.
const SYMBOL_TEXTURE: ProgramTexture = ProgramTexture::new("texture", Stages::Fragment);

/// The icons' atlas, of text with icons.
const SYMBOL_TEXTURE_ICON: ProgramTexture = ProgramTexture::new("texture_icon", Stages::Fragment);

/// The icons' program. Its draws read only the icons' opacity from rows.
pub static SYMBOL_ICON: Program = Program {
    name: "SymbolIconShader",
    buffers: SYMBOL_BUFFERS,
    paint_params: Some(Stages::Vertex),
    projection: Projection::PerDraw,
    clip_layer_depth: true,
    attributes: SYMBOL_ATTRIBUTES,
    instance_attributes: &[],
    textures: &[SYMBOL_TEXTURE, ProgramTexture::UNUSED, GROUND_DEPTH, FEATURE_ROWS_TEXTURE],
    properties: &[],
    defines: &["FEATURE_ROWS", "PER_FEATURE_COLOR"],
    sources: Sources::NONE
        .wgsl(&wgsl::SYMBOL_ICON)
        .msl(&msl::SYMBOL_ICON)
        .glsl(&glsl::SYMBOL_ICON)
        .glsl_es(&glsl::SYMBOL_ICON_ES),
};

/// [`SYMBOL_ICON`], reading the rows from a storage buffer.
pub static SYMBOL_ICON_ROW_BUFFER: Program = Program {
    name: "SymbolIconRowBufferShader",
    buffers: SYMBOL_ROW_BUFFERS,
    textures: &[SYMBOL_TEXTURE, ProgramTexture::UNUSED, GROUND_DEPTH],
    // No GL ES, whose vertex stages read no storage buffers.
    sources: Sources::NONE
        .wgsl(&wgsl::SYMBOL_ICON_ROW_BUFFER)
        .msl(&msl::SYMBOL_ICON_ROW_BUFFER)
        .glsl(&glsl::SYMBOL_ICON_ROW_BUFFER),
    ..SYMBOL_ICON
};

/// The program of text, and of SDF icons.
pub static SYMBOL_SDF: Program = Program {
    name: "SymbolSDFShader",
    buffers: SYMBOL_BUFFERS,
    paint_params: Some(Stages::Vertex),
    projection: Projection::PerDraw,
    clip_layer_depth: true,
    attributes: SYMBOL_ATTRIBUTES,
    instance_attributes: &[],
    textures: &[SYMBOL_TEXTURE, ProgramTexture::UNUSED, GROUND_DEPTH, FEATURE_ROWS_TEXTURE],
    properties: &[],
    defines: &["FEATURE_ROWS", "PER_FEATURE_COLOR"],
    sources: Sources::NONE
        .wgsl(&wgsl::SYMBOL_SDF)
        .msl(&msl::SYMBOL_SDF)
        .glsl(&glsl::SYMBOL_SDF)
        .glsl_es(&glsl::SYMBOL_SDF_ES),
};

/// [`SYMBOL_SDF`], reading the rows from a storage buffer.
pub static SYMBOL_SDF_ROW_BUFFER: Program = Program {
    name: "SymbolSDFRowBufferShader",
    buffers: SYMBOL_ROW_BUFFERS,
    textures: &[SYMBOL_TEXTURE, ProgramTexture::UNUSED, GROUND_DEPTH],
    // No GL ES, whose vertex stages read no storage buffers.
    sources: Sources::NONE
        .wgsl(&wgsl::SYMBOL_SDF_ROW_BUFFER)
        .msl(&msl::SYMBOL_SDF_ROW_BUFFER)
        .glsl(&glsl::SYMBOL_SDF_ROW_BUFFER),
    ..SYMBOL_SDF
};

/// The program of text with icons in it.
pub static SYMBOL_TEXT_AND_ICON: Program = Program {
    name: "SymbolTextAndIconShader",
    buffers: SYMBOL_BUFFERS,
    paint_params: Some(Stages::Vertex),
    projection: Projection::PerDraw,
    clip_layer_depth: true,
    attributes: SYMBOL_TEXT_AND_ICON_ATTRIBUTES,
    instance_attributes: &[],
    textures: &[SYMBOL_TEXTURE, SYMBOL_TEXTURE_ICON, GROUND_DEPTH, FEATURE_ROWS_TEXTURE],
    properties: &[],
    defines: &["FEATURE_ROWS", "PER_FEATURE_COLOR"],
    sources: Sources::NONE
        .wgsl(&wgsl::SYMBOL_TEXT_AND_ICON)
        .msl(&msl::SYMBOL_TEXT_AND_ICON)
        .glsl(&glsl::SYMBOL_TEXT_AND_ICON)
        .glsl_es(&glsl::SYMBOL_TEXT_AND_ICON_ES),
};

/// [`SYMBOL_TEXT_AND_ICON`], reading the rows from a storage buffer.
pub static SYMBOL_TEXT_AND_ICON_ROW_BUFFER: Program = Program {
    name: "SymbolTextAndIconRowBufferShader",
    buffers: SYMBOL_ROW_BUFFERS,
    textures: &[SYMBOL_TEXTURE, SYMBOL_TEXTURE_ICON, GROUND_DEPTH],
    // No GL ES, whose vertex stages read no storage buffers.
    sources: Sources::NONE
        .wgsl(&wgsl::SYMBOL_TEXT_AND_ICON_ROW_BUFFER)
        .msl(&msl::SYMBOL_TEXT_AND_ICON_ROW_BUFFER)
        .glsl(&glsl::SYMBOL_TEXT_AND_ICON_ROW_BUFFER),
    ..SYMBOL_TEXT_AND_ICON
};
