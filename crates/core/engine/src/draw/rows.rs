//! Feature rows: a layer's data-driven paint values, one row per feature,
//! which its programs read by the row of each vertex's feature.
//!
//! A layer's binders ([`PaintBinders`]) write a feature's values once, into
//! the feature's row of their [`InterleavedVertexBuffer`], rather than into
//! each of its vertices. A layout calls `populate` with the number of rows,
//! not vertices, gives each vertex its feature's row ([`FeatureRowVertex`]),
//! and pads the rows to whole texels ([`pad_rows`]). A feature-state change
//! rewrites the feature's row.
//!
//! A draw's shader key lays out its rows: how many quads of four words a row
//! has ([`row_quads`]), as `ROW_QUADS`, and where in it each property's
//! values are, in words ([`row_offset`]), as `ROW_<NAME>`, which the
//! shaders compile in. A property without one, [`NOT_IN_ROW`], takes the
//! layer's value. The variants that read rows have the define
//! [`FEATURE_ROWS_DEFINE`], and read the vertex's row from [`FEATURE`].
//!
//! A device that binds vertex buffers ([`Caps::binds_vertex_buffers`]) reads
//! the rows as a storage buffer of quads ([`feature_rows_buffer`]); the
//! others, GL among them, from a texture of a texel per quad, `RGBA32F`
//! ([`FEATURE_ROWS_TEXTURE`]), which the bucket's upload makes and its
//! draws share ([`upload_rows`]), or which each draw writes for rows that
//! feature state rewrites. A layer has a program of each: its
//! sources, the same but for how they read the rows, take the snippets of
//! `wgsl`, `msl` and `glsl` for the one or the other.
//!
//! A value's words sit at an offset that is a multiple of its size, up to a
//! texel: four words (a color's two zoom stops, a pattern's place in the
//! atlas) start a texel, and two (a number's two zoom stops) share one.

use mln_gfx::gfx_types::AttributeDataType;
use mln_gfx::gpu::{Caps, TextureFormat};
use mln_gfx::shaders::bindings::{TextureSlot, VerticesBinding};
use mln_gfx::shaders::program::{Attribute, ProgramBuffer, ProgramTexture, Stages, Variants, VertexWord};
use mln_gfx::texture2d::SamplerState;
use mln_gfx::types::{TextureFilterType, TextureWrapType};

use crate::draw::objects::Mesh;
use crate::draw::resources::Resources;
use crate::layer::binders::{InterleavedVertexBuffer, LayerBinders, PaintBinders, PaintPropertyBinderBase};
use crate::layer::bucket::Upload;
use crate::layer::bucket_geometry::{BucketGeometry, paint_vertices, row_texture};

/// Property names and word offsets for a draw's shader, including the row size in quads.
pub type RowLayout = Vec<(&'static str, u32)>;

/// The define of the variants whose draws read some of their values from
/// their features' rows.
pub const FEATURE_ROWS_DEFINE: &str = "FEATURE_ROWS";

/// The row offset of a property that takes the layer's value rather than
/// the feature's row.
pub const NOT_IN_ROW: u32 = u32::MAX;

/// The bytes a row is a multiple of: a texel of the rows' texture, four
/// `f32`s.
pub const ROW_ALIGNMENT: usize = 16;

/// The texels of a row of the rows' texture, at most: a texture of fewer
/// rows is as wide as it has texels. The shaders find the texel of a word
/// with a shift and a mask by it, rather than the texture's width.
const ROW_TEXELS: usize = 1 << ROW_TEXELS_SHIFT;

/// The log2 of [`ROW_TEXELS`], which the shaders' row reads spell out.
const ROW_TEXELS_SHIFT: usize = 10;

/// The attribute of the row of a vertex's feature, which the variants that
/// read rows read.
pub const FEATURE: Attribute =
    Attribute::new("feature", AttributeDataType::UInt).only_in(Variants::Defined(FEATURE_ROWS_DEFINE));

/// The texture of the rows, which a program's vertex stage reads texel by
/// texel where the device binds no vertex buffers.
pub const FEATURE_ROWS_TEXTURE: ProgramTexture =
    ProgramTexture::texels("feature_rows", Stages::Vertex).only_in(Variants::Defined(FEATURE_ROWS_DEFINE));

/// The storage buffer of the rows, `featureRows`, at vertex buffer slot
/// `slot`, which a program's vertex stage reads where the device binds
/// vertex buffers.
#[must_use]
pub const fn feature_rows_buffer(slot: usize) -> ProgramBuffer {
    ProgramBuffer::vertices("featureRows", slot, VertexWord::Float4).only_in(Variants::Defined(FEATURE_ROWS_DEFINE))
}

/// The row of a vertex's feature in its bucket's rows.
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub struct FeatureRowVertex {
    pub row: u32,
}

crate::vertex_attributes!(FeatureRowVertex { row => "feature": UInt });

/// Whether a device of `caps` reads the rows as a storage buffer, rather
/// than from a texture.
#[must_use]
pub fn reads_row_buffer(caps: &Caps) -> bool {
    caps.binds_vertex_buffers
}

/// Pads `rows` to whole texels of the rows' texture. A layout calls it on
/// each layer's binders before it populates them.
pub fn pad_rows(rows: &mut InterleavedVertexBuffer) {
    rows.extend_vertex_format(0, ROW_ALIGNMENT);
}

/// Pads each layer's rows of `binders` ([`pad_rows`]), and whether any
/// layer has rows: a property whose value varies by feature.
pub fn pad_layer_rows<P: PaintBinders>(binders: &mut LayerBinders<P>) -> bool {
    let mut has_rows = false;
    for binders in binders.values_mut() {
        let rows = binders.vertices_mut();
        pad_rows(rows);
        has_rows |= rows.stride > 0;
    }
    has_rows
}

/// The quads of a row of `rows`: texels of the rows' texture, or vectors
/// of their storage buffer, four words each.
#[must_use]
pub fn row_quads(rows: &InterleavedVertexBuffer) -> u32 {
    (rows.stride / ROW_ALIGNMENT) as u32
}

/// Where a draw finds the values of `binder`'s property in a row of `rows`,
/// in words, or [`NOT_IN_ROW`] where it takes the layer's value: of a
/// property that is `constant` now, or whose binder wrote no values.
#[must_use]
pub fn row_offset(binder: &dyn PaintPropertyBinderBase, rows: &InterleavedVertexBuffer, constant: bool) -> u32 {
    row_offset_of(binder, rows, constant, 0)
}

/// [`row_offset`] of the binder's attribute `index`, for a binder of more
/// than one, as a pattern's: its place in the atlas (0) and its pixel ratio
/// (2).
#[must_use]
pub fn row_offset_of(
    binder: &dyn PaintPropertyBinderBase,
    rows: &InterleavedVertexBuffer,
    constant: bool,
    index: usize,
) -> u32 {
    if constant || binder.binder_vertex_count(rows) == 0 {
        return NOT_IN_ROW;
    }
    binder.attribute(rows, index).map_or(NOT_IN_ROW, |(_, offset)| offset / 4)
}

/// Names the rows of each layer of `binders` ([`Upload::rows`]).
pub fn upload_rows<P: PaintBinders>(up: &mut Upload<'_>, binders: &mut LayerBinders<P>) {
    for (layer_id, binders) in binders.iter_mut() {
        up.rows(layer_id, binders);
    }
}

/// How a program samples the rows' texture: texel by texel.
pub(crate) const ROW_SAMPLER: SamplerState = SamplerState {
    compare: None,
    filter: TextureFilterType::Nearest,
    wrap_u: TextureWrapType::Clamp,
    wrap_v: TextureWrapType::Clamp,
    max_anisotropy: 1,
    mipmapped: false,
};

/// The texels of the rows' texture of `texels`, a layer's rows, and its
/// size: [`ROW_TEXELS`] a line, with the last line padded.
pub(crate) fn row_texels(mut texels: Vec<u8>) -> (Vec<u8>, mln_gfx::Size) {
    let count = (texels.len() / ROW_ALIGNMENT).max(1);
    let width = count.min(ROW_TEXELS);
    let height = count.div_ceil(ROW_TEXELS);
    texels.resize(width * height * ROW_ALIGNMENT, 0);
    (texels, mln_gfx::Size::new(width as u32, height as u32))
}

/// Makes `rows`, the rows of a layer's binders in a bucket of `geometry`,
/// what `mesh` reads: as the storage buffer `buffer_id` on a device that
/// reads rows from a buffer, and otherwise as the texture at
/// `texture_slot`, the one the bucket's upload made. Values that
/// `depend_on_feature_state` stay with the bucket, which the draws copy,
/// into a texture of the mesh's that it writes again where it has one of
/// the size.
pub fn bind_rows(
    res: &mut Resources<'_>,
    mesh: &Mesh,
    geometry: &BucketGeometry,
    rows: &InterleavedVertexBuffer,
    depend_on_feature_state: bool,
    buffer_id: VerticesBinding,
    texture_slot: TextureSlot,
) {
    if reads_row_buffer(res.caps()) {
        let buffer = paint_vertices(res, geometry, rows, depend_on_feature_state);
        mesh.read_as_storage(res, buffer_id, buffer);
        return;
    }
    if !depend_on_feature_state && let Some(texture) = row_texture(geometry, rows) {
        mesh.set_texture(res, texture_slot, Some(&texture));
        return;
    }
    debug_assert!(!rows.shared_vertex_vector.is_moved(), "rows that the bucket's upload moved without a texture");
    let (texels, size) = row_texels(rows.shared_vertex_vector.data().into_owned());
    let texture = match mesh.texture(res, texture_slot) {
        Some(texture) if res.texture_size(texture) == size => texture.clone(),
        _ => res.texture(TextureFormat::Rgba32Float, ROW_SAMPLER),
    };
    match res.write_texture(&texture, &texels, size) {
        Ok(()) => mesh.set_texture(res, texture_slot, Some(&texture)),
        Err(error) => res.fail(format!("couldn't write a layer's feature rows: {error}")),
    }
}

/// The WGSL of reading rows: `feature_rows!(texture)` or
/// `feature_rows!(buffer)`, for a program's vertex stage.
///
/// Where its variant reads rows ([`FEATURE_ROWS_DEFINE`]), it declares
/// `NOT_IN_ROW`, `Row`, a vertex's row, which `load_row(feature, quads)`
/// loads from the feature's row number and the draw's quads a row, and
/// `row_quad(row, offset)` and `row_pair(row, offset)`, the four or two
/// words at `offset` (in words) of the row. `load_row` reads the row's first
/// two quads, which hold most rows, so that the properties there take their
/// values from registers; a property further on reads its own quad.
///
/// Both kinds of variant declare the paint functions, which in a variant
/// without rows take the layer's value, and a row of `u32`:
///
/// - `paint_color(value, row, offset, t)`: the layer's color `value`, or
///   the feature's, at `offset` in its row, its two zooms' colors mixed by
///   `t`;
/// - `paint_float(value, row, offset, t)`: a number, likewise;
/// - `paint_quad(value, row, offset)`: four words, unmixed, as a pattern's
///   place in the atlas.
#[macro_export]
macro_rules! rows_wgsl_feature_rows {
    (texture) => {
        concat!(
            "#ifdef ROW_INLINE\n",
            $crate::rows_wgsl_inline!(),
            "#else\n",
            "#ifdef FEATURE_ROWS\n",
            r"
// The quad `quad` of the rows, a texel of their texture, which is 1024
// texels wide, or as wide as its texels where it has fewer.
fn fetch_quad(quad: u32) -> vec4<f32> {
    return textureLoad(feature_rows, vec2<u32>(quad & 1023u, quad >> 10u), 0);
}
",
            $crate::rows_wgsl_paint!(),
            "#endif\n"
        )
    };
    (buffer) => {
        concat!(
            "#ifdef ROW_INLINE\n",
            $crate::rows_wgsl_inline!(),
            "#else\n",
            "#ifdef FEATURE_ROWS\n",
            r"
// The quad `quad` of the rows.
fn fetch_quad(quad: u32) -> vec4<f32> {
    return featureRows[quad];
}
",
            $crate::rows_wgsl_paint!(),
            "#endif\n"
        )
    };
}

/// The rows and paint functions of [`rows_wgsl_feature_rows`], after its
/// `fetch_quad`.
#[doc(hidden)]
#[macro_export]
macro_rules! rows_wgsl_paint {
    () => {
        r"
const NOT_IN_ROW: u32 = 0xffffffffu;

// A vertex's row: its first quad, and its first two quads.
struct Row {
    start: u32,
    q0: vec4<f32>,
    q1: vec4<f32>,
}

// The row of the feature `feature`, of `quads` quads a row.
fn load_row(feature: u32, quads: u32) -> Row {
    var row: Row;
    row.start = feature * quads;
    row.q0 = fetch_quad(row.start);
    row.q1 = row.q0;
    if (quads > 1u) {
        row.q1 = fetch_quad(row.start + 1u);
    }
    return row;
}

// The quad that holds the word `offset` of `row`.
fn row_quad(row: Row, offset: u32) -> vec4<f32> {
    let quad = offset >> 2u;
    if (quad == 0u) {
        return row.q0;
    }
    if (quad == 1u) {
        return row.q1;
    }
    return fetch_quad(row.start + quad);
}

// The two words at `offset` of `row`: a number's two zoom stops, which
// start at an even word.
fn row_pair(row: Row, offset: u32) -> vec2<f32> {
    let quad = row_quad(row, offset);
    return select(quad.xy, quad.zw, (offset & 2u) != 0u);
}

fn paint_color(value: vec4<f32>, row: Row, offset: u32, t: f32) -> vec4<f32> {
    if (offset == NOT_IN_ROW) {
        return value;
    }
    return unpack_mix_color(row_quad(row, offset), t);
}

fn paint_float(value: f32, row: Row, offset: u32, t: f32) -> f32 {
    if (offset == NOT_IN_ROW) {
        return value;
    }
    return unpack_mix_float(row_pair(row, offset), t);
}

fn paint_quad(value: vec4<f32>, row: Row, offset: u32) -> vec4<f32> {
    if (offset == NOT_IN_ROW) {
        return value;
    }
    return row_quad(row, offset);
}
#else
fn paint_color(value: vec4<f32>, row: u32, offset: u32, t: f32) -> vec4<f32> {
    return value;
}

fn paint_float(value: f32, row: u32, offset: u32, t: f32) -> f32 {
    return value;
}

fn paint_quad(value: vec4<f32>, row: u32, offset: u32) -> vec4<f32> {
    return value;
}
#endif
"
    };
}

/// [`rows_wgsl_feature_rows`] in MSL. Each function takes the rows first,
/// as the parameter `FEATURE_ROWS_PARAM`, which a caller passes as
/// `FEATURE_ROWS_ARG`: the program's `featureRows` or `feature_rows`, or,
/// in a variant without rows, a placeholder.
#[macro_export]
macro_rules! rows_msl_feature_rows {
    (texture) => {
        concat!(
            "#ifdef ROW_INLINE\n",
            $crate::rows_msl_inline!(),
            "#else\n",
            "#if defined(FEATURE_ROWS)\n",
            r"
#define FEATURE_ROWS_PARAM texture2d<float, access::read> rows
#define FEATURE_ROWS_ARG feature_rows

static float4 fetch_quad(FEATURE_ROWS_PARAM, uint quad) {
    return rows.read(uint2(quad & 1023, quad >> 10));
}
",
            $crate::rows_msl_paint!(),
            "#endif\n"
        )
    };
    (buffer) => {
        concat!(
            "#ifdef ROW_INLINE\n",
            $crate::rows_msl_inline!(),
            "#else\n",
            "#if defined(FEATURE_ROWS)\n",
            r"
#define FEATURE_ROWS_PARAM device const float4* rows
#define FEATURE_ROWS_ARG featureRows

static float4 fetch_quad(FEATURE_ROWS_PARAM, uint quad) {
    return rows[quad];
}
",
            $crate::rows_msl_paint!(),
            "#endif\n"
        )
    };
}

/// The rows and paint functions of [`rows_msl_feature_rows`], after its
/// `fetch_quad`.
#[doc(hidden)]
#[macro_export]
macro_rules! rows_msl_paint {
    () => {
        r"
constant uint NOT_IN_ROW = 0xffffffffu;

struct Row {
    uint start;
    float4 q0;
    float4 q1;
};

static Row load_row(FEATURE_ROWS_PARAM, uint feature, uint quads) {
    Row row;
    row.start = feature * quads;
    row.q0 = fetch_quad(rows, row.start);
    row.q1 = quads > 1 ? fetch_quad(rows, row.start + 1) : row.q0;
    return row;
}

static float4 row_quad(FEATURE_ROWS_PARAM, Row row, uint offset) {
    const uint quad = offset >> 2;
    if (quad == 0) {
        return row.q0;
    }
    if (quad == 1) {
        return row.q1;
    }
    return fetch_quad(rows, row.start + quad);
}

static float2 row_pair(FEATURE_ROWS_PARAM, Row row, uint offset) {
    const float4 quad = row_quad(rows, row, offset);
    return (offset & 2) != 0 ? quad.zw : quad.xy;
}

static float4 paint_color(FEATURE_ROWS_PARAM, float4 value, Row row, uint offset, float t) {
    if (offset == NOT_IN_ROW) {
        return value;
    }
    return unpack_mix_color(row_quad(rows, row, offset), t);
}

static float paint_float(FEATURE_ROWS_PARAM, float value, Row row, uint offset, float t) {
    if (offset == NOT_IN_ROW) {
        return value;
    }
    return unpack_mix_float(row_pair(rows, row, offset), t);
}

static float4 paint_quad(FEATURE_ROWS_PARAM, float4 value, Row row, uint offset) {
    if (offset == NOT_IN_ROW) {
        return value;
    }
    return row_quad(rows, row, offset);
}
#else
#define FEATURE_ROWS_PARAM int rows
#define FEATURE_ROWS_ARG 0

static float4 paint_color(FEATURE_ROWS_PARAM, float4 value, uint row, uint offset, float t) {
    return value;
}

static float paint_float(FEATURE_ROWS_PARAM, float value, uint row, uint offset, float t) {
    return value;
}

static float4 paint_quad(FEATURE_ROWS_PARAM, float4 value, uint row, uint offset) {
    return value;
}
#endif
"
    };
}

/// [`rows_wgsl_feature_rows`] in GLSL, for Vulkan, D3D12 and GL ES: GL ES
/// has only the texture's. A draw's key gives the quads of a row
/// (`ROW_QUADS`), so `load_row` reads exactly those, without a branch.
#[macro_export]
macro_rules! rows_glsl_feature_rows {
    (texture) => {
        concat!(
            "#ifdef ROW_INLINE\n",
            $crate::rows_glsl_inline!(),
            "#else\n",
            "#ifdef FEATURE_ROWS\n",
            r"
// The quad `quad` of the rows, a texel of their texture, which is 1024
// texels wide, or as wide as its texels where it has fewer.
highp vec4 fetch_quad(highp uint quad) {
    return texelFetch(u_feature_rows, ivec2(int(quad & 1023u), int(quad >> 10u)), 0);
}
",
            $crate::rows_glsl_paint!(),
            "#endif\n"
        )
    };
    (buffer) => {
        concat!(
            "#ifdef ROW_INLINE\n",
            $crate::rows_glsl_inline!(),
            "#else\n",
            "#ifdef FEATURE_ROWS\n",
            r"
// The quad `quad` of the rows.
highp vec4 fetch_quad(highp uint quad) {
    return featureRows.words[quad];
}
",
            $crate::rows_glsl_paint!(),
            "#endif\n"
        )
    };
}

/// The rows and paint functions of [`rows_glsl_feature_rows`], after its
/// `fetch_quad`.
#[doc(hidden)]
#[macro_export]
macro_rules! rows_glsl_paint {
    () => {
        r"
#define NOT_IN_ROW 0xffffffffu

struct Row {
    highp uint start;
    highp vec4 q0;
    highp vec4 q1;
};

Row load_row(highp uint feature, highp uint quads) {
    Row row;
    row.start = feature * quads;
    row.q0 = fetch_quad(row.start);
    // A draw's key gives `quads` (ROW_QUADS), so this folds.
    row.q1 = quads > 1u ? fetch_quad(row.start + 1u) : row.q0;
    return row;
}

highp vec4 row_quad(Row row, highp uint offset) {
    highp uint quad = offset >> 2u;
    return quad == 0u ? row.q0 : quad == 1u ? row.q1 : fetch_quad(row.start + quad);
}

highp vec2 row_pair(Row row, highp uint offset) {
    highp vec4 quad = row_quad(row, offset);
    return (offset & 2u) != 0u ? quad.zw : quad.xy;
}

highp vec4 paint_color(highp vec4 value, Row row, highp uint offset, highp float t) {
    return offset == NOT_IN_ROW ? value : unpack_mix_color(row_quad(row, offset), t);
}

highp float paint_float(highp float value, Row row, highp uint offset, highp float t) {
    return offset == NOT_IN_ROW ? value : unpack_mix_float(row_pair(row, offset), t);
}

highp vec4 paint_quad(highp vec4 value, Row row, highp uint offset) {
    return offset == NOT_IN_ROW ? value : row_quad(row, offset);
}
#else
highp vec4 paint_color(highp vec4 value, highp uint row, highp uint offset, highp float t) {
    return value;
}

highp float paint_float(highp float value, highp uint row, highp uint offset, highp float t) {
    return value;
}

highp vec4 paint_quad(highp vec4 value, highp uint row, highp uint offset) {
    return value;
}
#endif
"
    };
}

/// The row functions of [`rows_wgsl_feature_rows`] in a variant whose draw
/// holds its one row itself (`ROW_INLINE`): every feature of its tile has the
/// same values, which a layer gives the draw's block as two quads.
#[doc(hidden)]
#[macro_export]
macro_rules! rows_wgsl_inline {
    () => {
        r"
const NOT_IN_ROW: u32 = 0xffffffffu;

// A draw's one row, of its two quads, which the draw holds itself.
struct Row {
    start: u32,
    q0: vec4<f32>,
    q1: vec4<f32>,
}

fn row_quad(row: Row, offset: u32) -> vec4<f32> {
    return select(row.q0, row.q1, (offset >> 2u) != 0u);
}

fn row_pair(row: Row, offset: u32) -> vec2<f32> {
    let quad = row_quad(row, offset);
    return select(quad.xy, quad.zw, (offset & 2u) != 0u);
}

fn paint_color(value: vec4<f32>, row: Row, offset: u32, t: f32) -> vec4<f32> {
    if (offset == NOT_IN_ROW) {
        return value;
    }
    return unpack_mix_color(row_quad(row, offset), t);
}

fn paint_float(value: f32, row: Row, offset: u32, t: f32) -> f32 {
    if (offset == NOT_IN_ROW) {
        return value;
    }
    return unpack_mix_float(row_pair(row, offset), t);
}

fn paint_quad(value: vec4<f32>, row: Row, offset: u32) -> vec4<f32> {
    if (offset == NOT_IN_ROW) {
        return value;
    }
    return row_quad(row, offset);
}
"
    };
}

/// The row functions of [`rows_glsl_feature_rows`] in a variant whose draw
/// holds its one row itself (`ROW_INLINE`): every feature of its tile has the
/// same values, which a layer gives the draw's block as two quads.
#[doc(hidden)]
#[macro_export]
macro_rules! rows_glsl_inline {
    () => {
        r"
#define NOT_IN_ROW 0xffffffffu

// A draw's one row, of its two quads, which the draw holds itself.
struct Row {
    highp uint start;
    highp vec4 q0;
    highp vec4 q1;
};

highp vec4 row_quad(Row row, highp uint offset) {
    return (offset >> 2u) == 0u ? row.q0 : row.q1;
}

highp vec2 row_pair(Row row, highp uint offset) {
    highp vec4 quad = row_quad(row, offset);
    return (offset & 2u) != 0u ? quad.zw : quad.xy;
}

highp vec4 paint_color(highp vec4 value, Row row, highp uint offset, highp float t) {
    return offset == NOT_IN_ROW ? value : unpack_mix_color(row_quad(row, offset), t);
}

highp float paint_float(highp float value, Row row, highp uint offset, highp float t) {
    return offset == NOT_IN_ROW ? value : unpack_mix_float(row_pair(row, offset), t);
}

highp vec4 paint_quad(highp vec4 value, Row row, highp uint offset) {
    return offset == NOT_IN_ROW ? value : row_quad(row, offset);
}
"
    };
}

/// The row functions of [`rows_msl_feature_rows`] in a variant whose draw
/// holds its one row itself (`ROW_INLINE`): every feature of its tile has the
/// same values, which a layer gives the draw's block as two quads.
#[doc(hidden)]
#[macro_export]
macro_rules! rows_msl_inline {
    () => {
        r"
#define FEATURE_ROWS_PARAM int rows
#define FEATURE_ROWS_ARG 0
constant uint NOT_IN_ROW = 0xffffffffu;

// A draw's one row, of its two quads, which the draw holds itself.
struct Row {
    uint start;
    float4 q0;
    float4 q1;
};

static float4 row_quad(FEATURE_ROWS_PARAM, Row row, uint offset) {
    return (offset >> 2) == 0 ? row.q0 : row.q1;
}

static float2 row_pair(FEATURE_ROWS_PARAM, Row row, uint offset) {
    const float4 quad = row_quad(rows, row, offset);
    return (offset & 2) != 0 ? quad.zw : quad.xy;
}

static float4 paint_color(FEATURE_ROWS_PARAM, float4 value, Row row, uint offset, float t) {
    return offset == NOT_IN_ROW ? value : unpack_mix_color(row_quad(rows, row, offset), t);
}

static float paint_float(FEATURE_ROWS_PARAM, float value, Row row, uint offset, float t) {
    return offset == NOT_IN_ROW ? value : unpack_mix_float(row_pair(rows, row, offset), t);
}

static float4 paint_quad(FEATURE_ROWS_PARAM, float4 value, Row row, uint offset) {
    return offset == NOT_IN_ROW ? value : row_quad(rows, row, offset);
}
"
    };
}

/// The GLSL snippet of reading rows.
pub mod glsl {
    pub use crate::rows_glsl_feature_rows as feature_rows;
}

/// The MSL snippet of reading rows.
pub mod msl {
    pub use crate::rows_msl_feature_rows as feature_rows;
}

/// The WGSL snippet of reading rows.
pub mod wgsl {
    pub use crate::rows_wgsl_feature_rows as feature_rows;
}
