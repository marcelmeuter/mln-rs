//! The fill extrusions' programs.

use mln_engine::draw::POS;
use mln_engine::draw::ground::GROUND_HEIGHT;
use mln_engine::draw::rows::{FEATURE_ROWS_DEFINE, FEATURE_ROWS_TEXTURE, feature_rows_buffer};
use mln_engine::draw::shadow::{SHADOW_MAP, SHADOWS_DEFINE};
use mln_gfx::gfx_types::AttributeDataType::{Short2, UInt, UShort2, UShort4};
use mln_gfx::shaders::program::{
    Attribute, Define, Program, ProgramBuffer, ProgramTexture, Projection, Stages, Variants, VertexWord,
};
use mln_gfx::shaders::source::Sources;

use super::elevation::ELEVATION_COLOR_DEFINE;
use super::ubo::{FillExtrusionDrawableUBO, FillExtrusionPropsUBO, FillExtrusionTilePropsUBO};
use super::{glsl, msl, wgsl};
use crate::shaders::IMAGE;

/// The fill extrusions' buffers. The uniform block is at slot 1, which
/// leaves slot 0 for the pattern's tiles. The fragment stages read the
/// uniform block too: the patterns', and those of the variants that color by
/// elevation, which light each fragment.
const FILL_EXTRUSION_DRAWABLE: ProgramBuffer =
    ProgramBuffer::storage::<FillExtrusionDrawableUBO>("drawableVector", Stages::Vertex);

const FILL_EXTRUSION_PROPS: ProgramBuffer = ProgramBuffer::uniform::<FillExtrusionPropsUBO>("props", 1, Stages::Both);

/// The define of the roofs' and walls' variants that darken the walls near
/// the ground, by the props' wall occlusion.
pub(crate) const WALL_OCCLUSION_DEFINE: &str = "WALL_OCCLUSION";

/// The defines that the roofs' and walls' text tests.
const FILL_EXTRUSION_DEFINES: &[&str] = &[WALL_OCCLUSION_DEFINE];

/// The define of the variant of [`FILL_EXTRUSION_GROUND_OCCLUSION`] that
/// darkens the frame by what the other drew into the layer's target.
pub(crate) const OCCLUSION_RESOLVE_DEFINE: &str = "OCCLUSION_RESOLVE";

const FILL_EXTRUSION_BUFFERS: &[ProgramBuffer] = &[FILL_EXTRUSION_DRAWABLE, FILL_EXTRUSION_PROPS];

const FILL_EXTRUSION_PATTERN_BUFFERS: &[ProgramBuffer] = &[
    FILL_EXTRUSION_DRAWABLE,
    ProgramBuffer::storage::<FillExtrusionTilePropsUBO>("tilePropsVector", Stages::Both),
    FILL_EXTRUSION_PROPS,
];

/// The ground occlusion's buffers: its vertex stage reads the base, height
/// and opacity of the layer's values.
const FILL_EXTRUSION_GROUND_OCCLUSION_BUFFERS: &[ProgramBuffer] =
    &[FILL_EXTRUSION_DRAWABLE, ProgramBuffer::uniform::<FillExtrusionPropsUBO>("props", 1, Stages::Vertex)];

/// What the ground occlusion's draws into the layer's target drew, which
/// its resolve darkens the frame by.
pub(crate) const GROUND_OCCLUSION: ProgramTexture =
    ProgramTexture::new("ground_occlusion", Stages::Fragment).only_in(Variants::Defined(OCCLUSION_RESOLVE_DEFINE));

/// The defines of the programs that color their roofs or walls.
const FILL_EXTRUSION_COLOR_DEFINES: &[&str] = &[
    ELEVATION_COLOR_DEFINE,
    PITCHED_ROOFS_DEFINE,
    WALL_OCCLUSION_DEFINE,
    SHADOWS_DEFINE,
    FEATURE_ROWS_DEFINE,
    "FEATURE_STREAM",
];

/// The defines of the pulled walls, which draw only under flat roofs.
const FILL_EXTRUSION_PULLED_DEFINES: &[&str] =
    &[ELEVATION_COLOR_DEFINE, WALL_OCCLUSION_DEFINE, SHADOWS_DEFINE, FEATURE_ROWS_DEFINE];

/// The defines of the pattern programs, which don't color by elevation.
const FILL_EXTRUSION_PATTERN_DEFINES: &[&str] =
    &[PITCHED_ROOFS_DEFINE, WALL_OCCLUSION_DEFINE, SHADOWS_DEFINE, FEATURE_ROWS_DEFINE, "FEATURE_STREAM"];

/// The define of the variants that color by elevation.
pub(crate) const ELEVATION_COLOR: Define = FILL_EXTRUSION.define(ELEVATION_COLOR_DEFINE);

/// The define of the variants that draw a bucket with roofs that aren't flat.
pub(crate) const PITCHED_ROOFS: Define = FILL_EXTRUSION.define(PITCHED_ROOFS_DEFINE);

/// The define of the walls' variants that darken near the ground.
pub(crate) const WALL_OCCLUSION: Define = FILL_EXTRUSION.define(WALL_OCCLUSION_DEFINE);

/// The define of the variants that receive directional shadows.
pub(crate) const SHADOWS: Define = FILL_EXTRUSION.define(SHADOWS_DEFINE);

/// The define of the ground occlusion's resolve variant.
pub(crate) const OCCLUSION_RESOLVE: Define = FILL_EXTRUSION_GROUND_OCCLUSION.define(OCCLUSION_RESOLVE_DEFINE);

/// The runs of colors by elevation ([`super::elevation`]), which the variants
/// that color by elevation read.
pub(crate) const ELEVATION_COLORS: ProgramTexture =
    ProgramTexture::texels("elevation_colors", Stages::Fragment).only_in(Variants::Defined(ELEVATION_COLOR_DEFINE));

/// The define of the programs' variants that draw a bucket with roofs that
/// aren't flat: they read where each vertex is on its roof.
pub(crate) const PITCHED_ROOFS_DEFINE: &str = "PITCHED_ROOFS";

/// Where a vertex is on its roof ([`super::bucket::FillExtrusionRoofVertex`]);
/// for a wall, its outline vertex.
const FILL_EXTRUSION_ROOF: Attribute = Attribute::new("roof", UShort4).only_in(Variants::Defined(PITCHED_ROOFS_DEFINE));

const FILL_EXTRUSION_DECIMALS_ED: Attribute = Attribute::new("decimals_ed", UShort2);
const FEATURE: Attribute = Attribute::new("feature", UInt).only_in(Variants::Defined("FEATURE_STREAM"));

/// A wall instance's outline vertex, and the outline vertex after it.
const FILL_EXTRUSION_OUTLINE_POS: Attribute = Attribute::new("outline_pos", Short2);

const FILL_EXTRUSION_NEXT_OUTLINE_POS: Attribute = Attribute::new("next_outline_pos", Short2);

const FILL_EXTRUSION_NEXT_DECIMALS_ED: Attribute = Attribute::new("next_decimals_ed", UShort2);

pub(crate) const FEATURE_ROWS: Define = FILL_EXTRUSION.define(FEATURE_ROWS_DEFINE);
pub(crate) const FEATURE_STREAM: Define = FILL_EXTRUSION.define("FEATURE_STREAM");

pub static FILL_EXTRUSION: Program = Program {
    name: "FillExtrusionShader",
    buffers: FILL_EXTRUSION_BUFFERS,
    paint_params: None,
    projection: Projection::PerDraw,
    clip_layer_depth: false,
    attributes: &[POS, FILL_EXTRUSION_DECIMALS_ED, FEATURE, GROUND_HEIGHT, FILL_EXTRUSION_ROOF],
    instance_attributes: &[],
    textures: &[ELEVATION_COLORS, SHADOW_MAP, FEATURE_ROWS_TEXTURE],
    properties: &[],
    defines: FILL_EXTRUSION_COLOR_DEFINES,
    sources: Sources::NONE
        .wgsl(&wgsl::FILL_EXTRUSION)
        .msl(&msl::FILL_EXTRUSION)
        .glsl(&glsl::FILL_EXTRUSION)
        .glsl_es(&glsl::FILL_EXTRUSION_ES)
        .defines(FILL_EXTRUSION_DEFINES),
};

/// [`FILL_EXTRUSION`] with feature rows in a storage buffer.
pub static FILL_EXTRUSION_ROW_BUFFER: Program = Program {
    name: "FillExtrusionRowBufferShader",
    buffers: &[FILL_EXTRUSION_BUFFERS[0], FILL_EXTRUSION_BUFFERS[1], feature_rows_buffer(1)],
    textures: &[ELEVATION_COLORS, SHADOW_MAP],
    sources: Sources::NONE
        .wgsl(&wgsl::FILL_EXTRUSION_ROW_BUFFER)
        .msl(&msl::FILL_EXTRUSION_ROW_BUFFER)
        .glsl(&glsl::FILL_EXTRUSION_ROW_BUFFER)
        .defines(FILL_EXTRUSION_DEFINES),
    ..FILL_EXTRUSION
};

pub static FILL_EXTRUSION_INSTANCED: Program = Program {
    name: "FillExtrusionInstancedShader",
    buffers: FILL_EXTRUSION_BUFFERS,
    paint_params: None,
    projection: Projection::PerDraw,
    clip_layer_depth: false,
    attributes: &[POS],
    instance_attributes: &[
        FILL_EXTRUSION_OUTLINE_POS,
        FILL_EXTRUSION_DECIMALS_ED,
        FEATURE,
        FILL_EXTRUSION_NEXT_OUTLINE_POS,
        FILL_EXTRUSION_NEXT_DECIMALS_ED,
        GROUND_HEIGHT,
        FILL_EXTRUSION_ROOF,
    ],
    textures: &[ELEVATION_COLORS, SHADOW_MAP, FEATURE_ROWS_TEXTURE],
    properties: &[],
    defines: FILL_EXTRUSION_COLOR_DEFINES,
    sources: Sources::NONE
        .wgsl(&wgsl::FILL_EXTRUSION_INSTANCED)
        .msl(&msl::FILL_EXTRUSION_INSTANCED)
        .glsl(&glsl::FILL_EXTRUSION_INSTANCED)
        .glsl_es(&glsl::FILL_EXTRUSION_INSTANCED_ES)
        .defines(FILL_EXTRUSION_DEFINES),
};

/// [`FILL_EXTRUSION_INSTANCED`] with feature rows in a storage buffer.
pub static FILL_EXTRUSION_INSTANCED_ROW_BUFFER: Program = Program {
    name: "FillExtrusionInstancedRowBufferShader",
    buffers: &[FILL_EXTRUSION_BUFFERS[0], FILL_EXTRUSION_BUFFERS[1], feature_rows_buffer(1)],
    textures: &[ELEVATION_COLORS, SHADOW_MAP],
    sources: Sources::NONE
        .wgsl(&wgsl::FILL_EXTRUSION_INSTANCED_ROW_BUFFER)
        .msl(&msl::FILL_EXTRUSION_INSTANCED_ROW_BUFFER)
        .glsl(&glsl::FILL_EXTRUSION_INSTANCED_ROW_BUFFER)
        .defines(FILL_EXTRUSION_DEFINES),
    ..FILL_EXTRUSION_INSTANCED
};

/// The walls of [`FILL_EXTRUSION_INSTANCED`] with every attribute per
/// vertex, for walls whose quads are in the vertex buffer.
pub static FILL_EXTRUSION_WALL: Program = Program {
    name: "FillExtrusionWallShader",
    buffers: FILL_EXTRUSION_BUFFERS,
    paint_params: None,
    projection: Projection::PerDraw,
    clip_layer_depth: false,
    attributes: &[
        POS,
        FILL_EXTRUSION_OUTLINE_POS,
        FILL_EXTRUSION_DECIMALS_ED,
        FEATURE,
        FILL_EXTRUSION_NEXT_OUTLINE_POS,
        FILL_EXTRUSION_NEXT_DECIMALS_ED,
        GROUND_HEIGHT,
        FILL_EXTRUSION_ROOF,
    ],
    instance_attributes: &[],
    textures: &[ELEVATION_COLORS, SHADOW_MAP, FEATURE_ROWS_TEXTURE],
    properties: &[],
    defines: FILL_EXTRUSION_COLOR_DEFINES,
    // The instanced walls' text with every attribute per vertex. No MSL:
    // Metal leaves out the walls of devices that rasterize on the CPU.
    sources: Sources::NONE
        .wgsl(&wgsl::FILL_EXTRUSION_INSTANCED)
        .glsl(&glsl::FILL_EXTRUSION_INSTANCED)
        .glsl_es(&glsl::FILL_EXTRUSION_INSTANCED_ES)
        .defines(FILL_EXTRUSION_DEFINES),
};

/// [`FILL_EXTRUSION_WALL`] with feature rows in a storage buffer.
pub static FILL_EXTRUSION_WALL_ROW_BUFFER: Program = Program {
    name: "FillExtrusionWallRowBufferShader",
    buffers: &[FILL_EXTRUSION_BUFFERS[0], FILL_EXTRUSION_BUFFERS[1], feature_rows_buffer(1)],
    textures: &[ELEVATION_COLORS, SHADOW_MAP],
    sources: Sources::NONE
        .wgsl(&wgsl::FILL_EXTRUSION_INSTANCED_ROW_BUFFER)
        .glsl(&glsl::FILL_EXTRUSION_INSTANCED_ROW_BUFFER)
        .defines(FILL_EXTRUSION_DEFINES),
    ..FILL_EXTRUSION_WALL
};

/// The walls of [`FILL_EXTRUSION_INSTANCED`] as quads without vertex
/// attributes: a vertex reads its wall's outline vertices and paint values
/// from storage buffers, by its index. Only under flat roofs: a program has
/// no slot left for the roofs' vertices.
pub static FILL_EXTRUSION_PULLED: Program = Program {
    name: "FillExtrusionPulledShader",
    buffers: &[
        FILL_EXTRUSION_BUFFERS[0],
        FILL_EXTRUSION_BUFFERS[1],
        ProgramBuffer::vertices("wallVertices", 0, VertexWord::Uint),
        feature_rows_buffer(1),
        ProgramBuffer::vertices("wallHeights", 2, VertexWord::Float).only_in(Variants::Standing),
    ],
    paint_params: None,
    projection: Projection::PerDraw,
    clip_layer_depth: false,
    attributes: &[],
    instance_attributes: &[],
    textures: &[ELEVATION_COLORS, SHADOW_MAP],
    properties: &[],
    defines: FILL_EXTRUSION_PULLED_DEFINES,
    // No GL ES, whose vertex stages read no storage buffers.
    sources: Sources::NONE
        .wgsl(&wgsl::FILL_EXTRUSION_PULLED)
        .msl(&msl::FILL_EXTRUSION_PULLED)
        .glsl(&glsl::FILL_EXTRUSION_PULLED)
        .defines(FILL_EXTRUSION_DEFINES),
};

pub static FILL_EXTRUSION_PATTERN: Program = Program {
    name: "FillExtrusionPatternShader",
    buffers: FILL_EXTRUSION_PATTERN_BUFFERS,
    paint_params: None,
    projection: Projection::PerDraw,
    clip_layer_depth: false,
    attributes: &[POS, FILL_EXTRUSION_DECIMALS_ED, FEATURE, GROUND_HEIGHT, FILL_EXTRUSION_ROOF],
    instance_attributes: &[],
    textures: &[IMAGE, SHADOW_MAP, FEATURE_ROWS_TEXTURE],
    properties: &[],
    defines: FILL_EXTRUSION_PATTERN_DEFINES,
    sources: Sources::NONE
        .wgsl(&wgsl::FILL_EXTRUSION_PATTERN)
        .msl(&msl::FILL_EXTRUSION_PATTERN)
        .glsl(&glsl::FILL_EXTRUSION_PATTERN)
        .glsl_es(&glsl::FILL_EXTRUSION_PATTERN_ES)
        .defines(FILL_EXTRUSION_DEFINES),
};

/// [`FILL_EXTRUSION_PATTERN`] with feature rows in a storage buffer.
pub static FILL_EXTRUSION_PATTERN_ROW_BUFFER: Program = Program {
    name: "FillExtrusionPatternRowBufferShader",
    buffers: &[
        FILL_EXTRUSION_PATTERN_BUFFERS[0],
        FILL_EXTRUSION_PATTERN_BUFFERS[1],
        FILL_EXTRUSION_PATTERN_BUFFERS[2],
        feature_rows_buffer(1),
    ],
    textures: &[IMAGE, SHADOW_MAP],
    sources: Sources::NONE
        .wgsl(&wgsl::FILL_EXTRUSION_PATTERN_ROW_BUFFER)
        .msl(&msl::FILL_EXTRUSION_PATTERN_ROW_BUFFER)
        .glsl(&glsl::FILL_EXTRUSION_PATTERN_ROW_BUFFER)
        .defines(FILL_EXTRUSION_DEFINES),
    ..FILL_EXTRUSION_PATTERN
};

pub static FILL_EXTRUSION_PATTERN_INSTANCED: Program = Program {
    name: "FillExtrusionPatternInstancedShader",
    buffers: FILL_EXTRUSION_PATTERN_BUFFERS,
    paint_params: None,
    projection: Projection::PerDraw,
    clip_layer_depth: false,
    attributes: &[POS],
    instance_attributes: &[
        FILL_EXTRUSION_OUTLINE_POS,
        FILL_EXTRUSION_DECIMALS_ED,
        FEATURE,
        FILL_EXTRUSION_NEXT_OUTLINE_POS,
        FILL_EXTRUSION_NEXT_DECIMALS_ED,
        GROUND_HEIGHT,
        FILL_EXTRUSION_ROOF,
    ],
    textures: &[IMAGE, SHADOW_MAP, FEATURE_ROWS_TEXTURE],
    properties: &[],
    defines: FILL_EXTRUSION_PATTERN_DEFINES,
    sources: Sources::NONE
        .wgsl(&wgsl::FILL_EXTRUSION_PATTERN_INSTANCED)
        .msl(&msl::FILL_EXTRUSION_PATTERN_INSTANCED)
        .glsl(&glsl::FILL_EXTRUSION_PATTERN_INSTANCED)
        .glsl_es(&glsl::FILL_EXTRUSION_PATTERN_INSTANCED_ES)
        .defines(FILL_EXTRUSION_DEFINES),
};

/// [`FILL_EXTRUSION_PATTERN_INSTANCED`] with feature rows in a storage buffer.
pub static FILL_EXTRUSION_PATTERN_INSTANCED_ROW_BUFFER: Program = Program {
    name: "FillExtrusionPatternInstancedRowBufferShader",
    buffers: &[
        FILL_EXTRUSION_PATTERN_BUFFERS[0],
        FILL_EXTRUSION_PATTERN_BUFFERS[1],
        FILL_EXTRUSION_PATTERN_BUFFERS[2],
        feature_rows_buffer(1),
    ],
    textures: &[IMAGE, SHADOW_MAP],
    sources: Sources::NONE
        .wgsl(&wgsl::FILL_EXTRUSION_PATTERN_INSTANCED_ROW_BUFFER)
        .msl(&msl::FILL_EXTRUSION_PATTERN_INSTANCED_ROW_BUFFER)
        .glsl(&glsl::FILL_EXTRUSION_PATTERN_INSTANCED_ROW_BUFFER)
        .defines(FILL_EXTRUSION_DEFINES),
    ..FILL_EXTRUSION_PATTERN_INSTANCED
};

/// [`FILL_EXTRUSION_WALL`] of the pattern walls.
pub static FILL_EXTRUSION_PATTERN_WALL: Program = Program {
    name: "FillExtrusionPatternWallShader",
    buffers: FILL_EXTRUSION_PATTERN_BUFFERS,
    paint_params: None,
    projection: Projection::PerDraw,
    clip_layer_depth: false,
    attributes: &[
        POS,
        FILL_EXTRUSION_OUTLINE_POS,
        FILL_EXTRUSION_DECIMALS_ED,
        FEATURE,
        FILL_EXTRUSION_NEXT_OUTLINE_POS,
        FILL_EXTRUSION_NEXT_DECIMALS_ED,
        GROUND_HEIGHT,
        FILL_EXTRUSION_ROOF,
    ],
    instance_attributes: &[],
    textures: &[IMAGE, SHADOW_MAP, FEATURE_ROWS_TEXTURE],
    properties: &[],
    defines: FILL_EXTRUSION_PATTERN_DEFINES,
    // As `FILL_EXTRUSION_WALL`.
    sources: Sources::NONE
        .wgsl(&wgsl::FILL_EXTRUSION_PATTERN_INSTANCED)
        .glsl(&glsl::FILL_EXTRUSION_PATTERN_INSTANCED)
        .glsl_es(&glsl::FILL_EXTRUSION_PATTERN_INSTANCED_ES)
        .defines(FILL_EXTRUSION_DEFINES),
};

/// [`FILL_EXTRUSION_PATTERN_WALL`] with feature rows in a storage buffer.
pub static FILL_EXTRUSION_PATTERN_WALL_ROW_BUFFER: Program = Program {
    name: "FillExtrusionPatternWallRowBufferShader",
    buffers: &[
        FILL_EXTRUSION_PATTERN_BUFFERS[0],
        FILL_EXTRUSION_PATTERN_BUFFERS[1],
        FILL_EXTRUSION_PATTERN_BUFFERS[2],
        feature_rows_buffer(1),
    ],
    textures: &[IMAGE, SHADOW_MAP],
    sources: Sources::NONE
        .wgsl(&wgsl::FILL_EXTRUSION_PATTERN_INSTANCED_ROW_BUFFER)
        .glsl(&glsl::FILL_EXTRUSION_PATTERN_INSTANCED_ROW_BUFFER)
        .defines(FILL_EXTRUSION_DEFINES),
    ..FILL_EXTRUSION_PATTERN_WALL
};

/// The ground's occlusion around the walls of [`FILL_EXTRUSION_INSTANCED`]:
/// an instance is a wall, and draws a quad on the ground around it. Its
/// draws into the layer's target keep, at each pixel, the occlusion of the
/// nearest wall, and those of its resolve variant (`OCCLUSION_RESOLVE`)
/// darken the frame by what the target holds at their pixels.
pub static FILL_EXTRUSION_GROUND_OCCLUSION: Program = Program {
    name: "FillExtrusionGroundOcclusionShader",
    buffers: FILL_EXTRUSION_GROUND_OCCLUSION_BUFFERS,
    paint_params: Some(Stages::Fragment),
    projection: Projection::PerDraw,
    clip_layer_depth: false,
    attributes: &[POS],
    instance_attributes: &[
        FILL_EXTRUSION_OUTLINE_POS,
        FILL_EXTRUSION_DECIMALS_ED,
        FEATURE,
        FILL_EXTRUSION_NEXT_OUTLINE_POS,
    ],
    textures: &[GROUND_OCCLUSION, ProgramTexture::UNUSED, FEATURE_ROWS_TEXTURE],
    properties: &[],
    defines: &[OCCLUSION_RESOLVE_DEFINE, FEATURE_ROWS_DEFINE, "FEATURE_STREAM"],
    sources: Sources::NONE
        .wgsl(&wgsl::FILL_EXTRUSION_GROUND_OCCLUSION)
        .msl(&msl::FILL_EXTRUSION_GROUND_OCCLUSION)
        .glsl(&glsl::FILL_EXTRUSION_GROUND_OCCLUSION)
        .glsl_es(&glsl::FILL_EXTRUSION_GROUND_OCCLUSION_ES),
};

/// [`FILL_EXTRUSION_GROUND_OCCLUSION`] with feature rows in a storage buffer.
pub static FILL_EXTRUSION_GROUND_OCCLUSION_ROW_BUFFER: Program = Program {
    name: "FillExtrusionGroundOcclusionRowBufferShader",
    buffers: &[
        FILL_EXTRUSION_GROUND_OCCLUSION_BUFFERS[0],
        FILL_EXTRUSION_GROUND_OCCLUSION_BUFFERS[1],
        feature_rows_buffer(1),
    ],
    textures: &[GROUND_OCCLUSION],
    sources: Sources::NONE
        .wgsl(&wgsl::FILL_EXTRUSION_GROUND_OCCLUSION_ROW_BUFFER)
        .msl(&msl::FILL_EXTRUSION_GROUND_OCCLUSION_ROW_BUFFER)
        .glsl(&glsl::FILL_EXTRUSION_GROUND_OCCLUSION_ROW_BUFFER),
    ..FILL_EXTRUSION_GROUND_OCCLUSION
};
