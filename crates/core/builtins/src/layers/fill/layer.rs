use mln_engine::draw::projection::{TileTransform, tile_projection_ubo};
use mln_engine::draw::rows::{
    FEATURE_ROWS_DEFINE, NOT_IN_ROW, RowLayout, bind_rows, reads_row_buffer, row_offset, row_offset_of, row_quads,
};
use mln_engine::draw::{
    Composite, Depth, Draw, DrawRange, Draws, Group, IndexBuffer, LayerFrame, Mesh, MeshDesc, Pass, Resources,
    SubLayer, Uniforms, VertexAttribute, VertexBinding,
};
use mln_engine::layer::binders::{PaintBinders as _, PaintPropertyBinderBase};
use mln_engine::layer::{
    BucketGeometry, EvaluateCx, EvaluatedLayer, Evaluation, Features, FrameTile, Hit, Layer, LayerValues, OnTerrain,
    PrepareCx, QueryRegion, ShadersCx, TileCx, TileData, bucket_indexes, bucket_vertices, paint_vertices,
};
use mln_engine::tile::{OverscaledTileID, UnwrappedTileID};
use mln_gfx::gpu::{Caps, ShaderKey};
use mln_gfx::projection_variant::ProjectionVariant;
use mln_gfx::shaders::bindings::{TextureSlot, VerticesBinding};
use mln_gfx::shaders::layer_ubo::ProjectionUBO;
use mln_gfx::shaders::program::Program;
use mln_gfx::{AttributeDataType, ColorMode, CullFaceMode, DepthMaskType, DrawMode};
use mln_style::color::Color;
use mln_style::expression::{Dependency, EvaluationContext};
use mln_style::layers::Fill;
use mln_style::layers::fill_layer::rounds_corners;
use mln_style::layers::fill_layer_properties::FillPaintProperties;
use mln_style::property::stage::PossiblyEvaluated;
use mln_style::types::TranslateAnchorType;

use crate::layers::atlas_binding::AtlasBinding;
use crate::layers::fill::bucket::{FillBinders, FillLayoutVertex, FillRowVertex};
use crate::layers::fill::corners::FillArcVertex;
use crate::layers::fill::programs::{self, FEATURE_WORD_DEFINE, ROUNDED_CORNERS_DEFINE};
use crate::layers::fill::ubo::{
    FillDrawableUBO, FillEvaluatedPropsUBO, FillOutlineDrawableUBO, FillPatternDrawableUBO, FillPatternTilePropsUBO,
};
use crate::layers::pattern::pattern_pixel_coord;
use crate::layers::pattern_layout::{FillLayoutSpec, PatternLayout};
use crate::layers::quads::{positions, pulled_quads_ranges};
use crate::layers::segments::SegmentBase;
use crate::layers::shader_tile_clip;

/// The ids of the buffers that the draws bind: the rows', the same in each
/// program that reads them from a storage buffer.
const OUTLINE_VERTICES_ID: VerticesBinding = programs::FILL_OUTLINE_PULLED.vertices_binding("outlineVertices");
const OUTLINE_ENDS_ID: VerticesBinding = programs::FILL_OUTLINE_PULLED.vertices_binding("outlineEnds");
const FEATURE_ROWS_ID: VerticesBinding = programs::FILL_ROW_BUFFER.vertices_binding("featureRows");
const PULLED_FEATURE_ROWS_ID: VerticesBinding = programs::FILL_OUTLINE_PULLED.vertices_binding("featureRows");
const _: () = {
    assert!(programs::FILL_OUTLINE_ROW_BUFFER.vertices_binding("featureRows").index() == FEATURE_ROWS_ID.index());
    assert!(programs::FILL_PATTERN_ROW_BUFFER.vertices_binding("featureRows").index() == FEATURE_ROWS_ID.index());
    assert!(
        programs::FILL_OUTLINE_PATTERN_ROW_BUFFER.vertices_binding("featureRows").index() == FEATURE_ROWS_ID.index()
    );
    assert!(
        programs::FILL_OUTLINE_INSTANCED_ROW_BUFFER.vertices_binding("featureRows").index() == FEATURE_ROWS_ID.index()
    );
    assert!(
        programs::FILL_OUTLINE_PATTERN_INSTANCED_ROW_BUFFER.vertices_binding("featureRows").index()
            == FEATURE_ROWS_ID.index()
    );
};

/// The slots of the programs' textures that the draws bind, the same in
/// each program that reads them.
const IMAGE_SLOT: TextureSlot = programs::FILL_PATTERN.texture_slot("image");
const FEATURE_ROWS_SLOT: TextureSlot = programs::FILL.texture_slot("feature_rows");
const _: () = {
    assert!(programs::FILL_PATTERN_ROW_BUFFER.texture_slot("image").index() == IMAGE_SLOT.index());
    assert!(programs::FILL_OUTLINE_PATTERN.texture_slot("image").index() == IMAGE_SLOT.index());
    assert!(programs::FILL_OUTLINE_PATTERN_ROW_BUFFER.texture_slot("image").index() == IMAGE_SLOT.index());
    assert!(programs::FILL_OUTLINE_PATTERN_INSTANCED.texture_slot("image").index() == IMAGE_SLOT.index());
    assert!(programs::FILL_OUTLINE_PATTERN_INSTANCED_ROW_BUFFER.texture_slot("image").index() == IMAGE_SLOT.index());
    assert!(programs::FILL_OUTLINE.texture_slot("feature_rows").index() == FEATURE_ROWS_SLOT.index());
    assert!(programs::FILL_PATTERN.texture_slot("feature_rows").index() == FEATURE_ROWS_SLOT.index());
    assert!(programs::FILL_OUTLINE_PATTERN.texture_slot("feature_rows").index() == FEATURE_ROWS_SLOT.index());
    assert!(programs::FILL_OUTLINE_INSTANCED.texture_slot("feature_rows").index() == FEATURE_ROWS_SLOT.index());
    assert!(programs::FILL_OUTLINE_PATTERN_INSTANCED.texture_slot("feature_rows").index() == FEATURE_ROWS_SLOT.index());
};

/// The outlines' line width, which the style spec doesn't give. The render
/// tests' expected images have outlines of 1 px and of 2 px; the outline
/// shaders fade the pixels on both sides of a fill's edge by their distance
/// from it, which a 2 px line covers. A device that
/// draws no lines this wide draws each segment of an outline as an instance
/// of a quad, which the instanced outline shaders lay over the pixels such a
/// line covers. One that rasterizes on the CPU, where an instance costs about
/// as much as a draw, draws its 1 px lines instead.
///
/// A device that binds vertex buffers for shaders to read as storage buffers
/// draws the quads without instances, four vertices a segment without
/// attributes: the shader reads the segment's ends from the buffers the
/// instances would, by the vertex's index, its feature's row with its start,
/// and its paint values from the layer's block or the rows. A layer with a
/// pattern and a bucket whose fills round their corners draw instances there
/// too: a vertex stage reads no more vertex buffers than the pulled
/// outlines' ends and a feature's rows.
const LINE_WIDTH: f32 = 2.0;

/// Whether the layer draws the outlines as quads, which read the buckets'
/// outline ends, rather than as lines (`LINE_WIDTH`).
pub(crate) fn draws_outline_quads(caps: &Caps) -> bool {
    caps.max_line_width < LINE_WIDTH && !caps.cpu_rasterizer
}

/// How a layer's outlines draw.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Outlines {
    /// The bucket's lines.
    Lines,
    /// Instances of a quad, one per bucket vertex.
    Instanced,
    /// Quads without attributes, whose shader reads the bucket's vertices
    /// and their outline ends by vertex index.
    Pulled,
}

impl Outlines {
    /// How the outlines of a layer draw on `res`'s device, with a `pattern`
    /// or not, of a bucket whose fills round their corners or not, and
    /// whose layer's values vary by feature (`rows`) or not: the pulled
    /// outlines read rows from a storage buffer only.
    fn of(res: &Resources<'_>, pattern: bool, rounds_corners: bool, rows: bool) -> Outlines {
        let caps = res.caps();
        let pulls = if rows { reads_row_buffer(caps) } else { caps.binds_vertex_buffers };
        if !draws_outline_quads(caps) {
            Outlines::Lines
        } else if pulls && !pattern && !rounds_corners {
            Outlines::Pulled
        } else {
            Outlines::Instanced
        }
    }
}

/// The programs of the fills and of the outlines of a layer with a
/// `pattern` or not, whose outlines draw as `outlines`, which read rows
/// from a storage buffer (`row_buffer`) or not.
fn fill_programs(pattern: bool, outlines: Outlines, row_buffer: bool) -> (&'static Program, &'static Program) {
    use programs::{
        FILL, FILL_OUTLINE, FILL_OUTLINE_INSTANCED, FILL_OUTLINE_INSTANCED_ROW_BUFFER, FILL_OUTLINE_PATTERN,
        FILL_OUTLINE_PATTERN_INSTANCED, FILL_OUTLINE_PATTERN_INSTANCED_ROW_BUFFER, FILL_OUTLINE_PATTERN_ROW_BUFFER,
        FILL_OUTLINE_PULLED, FILL_OUTLINE_ROW_BUFFER, FILL_PATTERN, FILL_PATTERN_ROW_BUFFER, FILL_ROW_BUFFER,
    };
    match (pattern, outlines, row_buffer) {
        (false, Outlines::Lines, false) => (&FILL, &FILL_OUTLINE),
        (false, Outlines::Lines, true) => (&FILL_ROW_BUFFER, &FILL_OUTLINE_ROW_BUFFER),
        (false, Outlines::Instanced, false) => (&FILL, &FILL_OUTLINE_INSTANCED),
        (false, Outlines::Instanced, true) => (&FILL_ROW_BUFFER, &FILL_OUTLINE_INSTANCED_ROW_BUFFER),
        (false, Outlines::Pulled, false) => (&FILL, &FILL_OUTLINE_PULLED),
        (false, Outlines::Pulled, true) => (&FILL_ROW_BUFFER, &FILL_OUTLINE_PULLED),
        (true, Outlines::Lines, false) => (&FILL_PATTERN, &FILL_OUTLINE_PATTERN),
        (true, Outlines::Lines, true) => (&FILL_PATTERN_ROW_BUFFER, &FILL_OUTLINE_PATTERN_ROW_BUFFER),
        (true, Outlines::Instanced | Outlines::Pulled, false) => (&FILL_PATTERN, &FILL_OUTLINE_PATTERN_INSTANCED),
        (true, Outlines::Instanced | Outlines::Pulled, true) => {
            (&FILL_PATTERN_ROW_BUFFER, &FILL_OUTLINE_PATTERN_INSTANCED_ROW_BUFFER)
        }
    }
}

/// Whether `program` is the pulled outlines'.
fn is_pulled(program: &Program) -> bool {
    std::ptr::eq(program, &raw const programs::FILL_OUTLINE_PULLED)
}

/// The attributes of an instanced outline's ends, which read the bucket's
/// vertices, with their features' rows where they have them, and outline
/// ends.
const OUTLINE_POS: &[VertexAttribute] =
    &[VertexAttribute { name: "outline_pos", format: AttributeDataType::Short2, offset: 0 }];
const ROW_OUTLINE_POS: &[VertexAttribute] = &[
    VertexAttribute { name: "outline_pos", format: AttributeDataType::Short2, offset: 0 },
    VertexAttribute {
        name: "feature",
        format: AttributeDataType::UInt,
        offset: std::mem::offset_of!(FillRowVertex, feature) as u32,
    },
];
const OUTLINE_END: &[VertexAttribute] =
    &[VertexAttribute { name: "outline_end", format: AttributeDataType::Short2, offset: 0 }];

/// The attributes of how an instanced outline's ends move with the corner
/// distance, which read the bucket's arcs.
const OUTLINE_POS_ARC: &[VertexAttribute] =
    &[VertexAttribute { name: "outline_pos_arc", format: AttributeDataType::Short4, offset: 0 }];
const OUTLINE_END_ARC: &[VertexAttribute] =
    &[VertexAttribute { name: "outline_end_arc", format: AttributeDataType::Short4, offset: 0 }];

/// Whether a fill of `paint`, with a `pattern` or not, covers what is under
/// it: one opaque color, drawn straight onto the frame rather than through
/// a layer composite, which a layer draws only in the translucent pass.
fn fills_opaque(pattern: bool, paint: &FillPaintProperties<PossiblyEvaluated>) -> bool {
    !pattern
        && paint.fill_color.constant_or(&Color::default()).alpha() >= 1.0
        && paint.fill_opacity.constant_or(&0.0) >= 1.0
        && Composite::of(*paint.fill_layer_opacity.uniform(), *paint.fill_layer_blend.uniform()).is_none()
}

/// How a fill blends: an opaque one replaces what is under it, which its
/// shaders' alpha of 1 makes the same as blending it.
fn fill_color_mode(opaque: bool) -> ColorMode {
    if opaque { ColorMode::unblended() } else { ColorMode::alpha_blended() }
}

/// A draw the layer keeps of a tile.
struct FillDraw {
    mesh: Mesh,
    /// The sub-layer of the layer's depth the draw is at.
    sub_layer: SubLayer,
    depth: DepthMaskType,
    /// Whether the mesh reads the rows of the layer's values.
    rows: bool,
    /// Whether the mesh reads each feature's translation from its row
    /// (`ROW_TRANSLATE`), rather than moving all of them by the layer's.
    translate_in_row: bool,
    /// Gives the mesh its pattern's atlas before each frame draws it.
    atlases: Option<AtlasBinding>,
}

impl FillDraw {
    /// A draw of `geometry` with `shader` and `color_mode`, without culling,
    /// which binds the textures of `atlases` before each frame draws it.
    fn new(
        res: &mut Resources<'_>,
        shader: ShaderKey,
        color_mode: ColorMode,
        sub_layer: SubLayer,
        depth: DepthMaskType,
        geometry: FillGeometry,
        atlases: Option<&AtlasBinding>,
    ) -> FillDraw {
        let textures = atlases.map(|atlases| atlases.textures(&shader)).unwrap_or_default();
        let translate_in_row = shader.row_layout().iter().any(|&(name, _)| name == "TRANSLATE");
        let FillGeometry { vertices, vertex_count, instances, mode, indexes, ranges } = geometry;
        let mesh = res.mesh(MeshDesc {
            shader,
            color_mode,
            cull_face_mode: CullFaceMode::disabled(),
            mode,
            vertices,
            // With no ranges, it draws nothing and has no vertices.
            vertex_count: if ranges.is_empty() { 0 } else { vertex_count },
            instances,
            indexes,
            ranges,
            textures,
        });
        FillDraw { mesh, sub_layer, depth, rows: false, translate_in_row, atlases: atlases.cloned() }
    }
}

/// What a draw draws: `vertex_count` vertices that `vertices` read, of each
/// instance that `instances` read, and the `ranges` of `indexes`, drawn as
/// `mode`.
struct FillGeometry {
    vertices: Vec<VertexBinding>,
    vertex_count: usize,
    instances: Option<Vec<VertexBinding>>,
    mode: DrawMode,
    indexes: IndexBuffer,
    ranges: Vec<DrawRange>,
}

/// What the layer keeps of a tile: its fill and its outline, as they were
/// built for the tile's bucket.
pub(crate) struct FillTile {
    /// Whether the draws fill with the layer's pattern.
    pattern: bool,
    /// Whether the cached fill mesh reads `color` and `opacity` from the
    /// layer's block rather than its features' rows.
    uniform_paint: bool,
    /// Whether the fill draws opaque ([`fills_opaque`]): unblended and
    /// writing depth, in the opaque pass where its layer draws there.
    /// [`set_opaque`](Self::set_opaque) changes it as the layer's values
    /// do.
    opaque: bool,
    /// Whether the outline uses rasterized `DrawMode::Lines` primitives (e.g.
    /// CPU WebGPU adapters), which keep stencil clipping because the shader
    /// only knows the centerline rather than the rasterized pixel offset.
    hardware_line_outline: bool,
    /// The fill of the bucket's triangles, if it has any.
    fill: Option<FillDraw>,
    /// The outline of the bucket's lines, if the layer outlines and the
    /// bucket has any.
    outline: Option<FillDraw>,
}

impl FillTile {
    /// Updates whether the fill draws opaque from the frame's `paint` values
    /// when its cached mesh reads `color` and `opacity` from uniforms.
    fn update_opaque(&mut self, res: &mut Resources<'_>, paint: &FillPaintProperties<PossiblyEvaluated>) {
        self.set_opaque(res, self.uniform_paint && fills_opaque(self.pattern, paint));
    }

    /// Makes the fill draw `opaque` or not from the next draw on: its mesh
    /// blends and its draw writes depth to match.
    fn set_opaque(&mut self, res: &mut Resources<'_>, opaque: bool) {
        if opaque == self.opaque {
            return;
        }
        self.opaque = opaque;
        if let Some(fill) = &mut self.fill {
            fill.mesh.set_color_mode(res, fill_color_mode(opaque));
            fill.depth = fill_depth(opaque);
        }
    }
}

/// The depth mask of a fill without a pattern: only an opaque one writes
/// depth.
fn fill_depth(opaque: bool) -> DepthMaskType {
    if opaque { DepthMaskType::ReadWrite } else { DepthMaskType::ReadOnly }
}

/// The blocks of a draw, of the program of a fill, an outline, or either
/// with a pattern.
enum FillBlocks {
    Fill(FillDrawableUBO),
    Outline(FillOutlineDrawableUBO),
    Pattern(FillPatternDrawableUBO, FillPatternTilePropsUBO),
}

impl FillBlocks {
    /// Pushes `draw` of `mesh` of the tile `tile`, with the blocks and
    /// `projection`, into `group`.
    fn push(self, group: &mut Group, mesh: &Mesh, tile: OverscaledTileID, projection: &ProjectionUBO, draw: Draw) {
        match self {
            FillBlocks::Fill(drawable) => group.push_at(mesh, tile, projection, draw, drawable),
            FillBlocks::Outline(drawable) => group.push_at(mesh, tile, projection, draw, drawable),
            FillBlocks::Pattern(drawable, tile_props) => {
                group.push_at(mesh, tile, projection, draw, (drawable, tile_props))
            }
        };
    }
}

/// The instanced outlines' quad: its vertices and indexes, which every
/// instanced outline reads.
struct OutlineQuad {
    vertex_count: usize,
    indexes: IndexBuffer,
    vertices: VertexBinding,
}

impl OutlineQuad {
    /// The quad, whose corners every instanced outline reads per vertex,
    /// made through `res`.
    fn new(res: &mut Resources<'_>) -> OutlineQuad {
        let vertices = res.vertices(&crate::layers::fill::fill_outline_vertices());
        let indexes = res.indexes(&crate::layers::fill::quad_strip_indices());
        OutlineQuad { vertex_count: vertices.count(), indexes, vertices: positions(&vertices) }
    }
}

/// What building the draws of a tile reads of the layer.
struct TileBuilder<'a> {
    /// The programs of the fills and the outlines, with or without a
    /// pattern.
    fill_program: &'static Program,
    outline_program: &'static Program,
    /// Whether the layer fills with a pattern.
    pattern: bool,
    /// Whether the layer's outline color is its fill color.
    outline_is_fill_color: bool,
    projection_variant: ProjectionVariant,
    /// The quad of the instanced outlines, where the layer draws them.
    outline_quad: Option<&'a OutlineQuad>,
    /// The triangles of the pulled outlines' quads
    /// ([`Resources::quad_indexes`]), where the layer draws them.
    pulled_indexes: Option<&'a IndexBuffer>,
    /// Whether the fills draw opaque ([`fills_opaque`]).
    opaque: bool,
}

impl TileBuilder<'_> {
    /// The draws of `tile`'s `bucket`, laid out with `evaluated`, if it has
    /// any to draw.
    fn build(
        &mut self,
        res: &mut Resources<'_>,
        tile_bucket: TileData<'_, RenderFillLayer>,
        binders: &FillBinders,
        evaluated: &FillPaintProperties<PossiblyEvaluated>,
    ) -> Option<FillTile> {
        let (bucket, geometry) = (tile_bucket.bucket, tile_bucket.geometry());
        let rows = &binders.interleaved_vertex_buffer;
        let has_rows = rows.stride > 0;
        // The fill reads its color and opacity from the layer's block where
        // neither varies by feature.
        let in_rows = |binder: &dyn PaintPropertyBinderBase, constant| row_offset(binder, rows, constant) != NOT_IN_ROW;
        let uniform_paint = !in_rows(&binders.fill_color, evaluated.fill_color.is_constant())
            && !in_rows(&binders.fill_opacity, evaluated.fill_opacity.is_constant());

        let fill_vertex_count = bucket.vertices.len();
        // The bucket's vertices with their features' rows where any of its
        // layers has rows, this one or another.
        let row_vertices = !bucket.row_vertices.is_empty();
        let vertex_buffer = if row_vertices {
            bucket_vertices(geometry, &bucket.row_vertices)
        } else {
            bucket_vertices(geometry, &bucket.vertices)
        };
        let arcs = bucket.rounds_corners.then(|| bucket_vertices(geometry, &bucket.arcs)).flatten();
        let vertices: Vec<VertexBinding> = vertex_buffer
            .as_ref()
            .map(|vertices| {
                if row_vertices {
                    VertexBinding::of::<FillRowVertex>(vertices)
                } else {
                    VertexBinding::of::<FillLayoutVertex>(vertices)
                }
            })
            .into_iter()
            .chain(arcs.as_ref().map(VertexBinding::of::<FillArcVertex>))
            .collect();

        // The outline draws in the fill color unless it has one of its own,
        // which a pattern doesn't default to.
        let do_outline = *evaluated.fill_antialias.uniform() && (!self.pattern || self.outline_is_fill_color);
        // The outlines fade at their edges, so they blend.
        let color_mode = ColorMode::alpha_blended();
        let hardware_line_outline = self.pulled_indexes.is_none() && self.outline_quad.is_none();
        let default_tile_clip = shader_tile_clip(res.caps(), self.projection_variant);
        // A variant reads the rows where the layer has any, with their
        // layout, and the arcs where the bucket's fills round their corners.
        // The pulled outlines read vertices of two words where the bucket's
        // have rows.
        let shader = |res: &mut Resources<'_>, program: &'static Program, outline: bool, tile_clip: bool| {
            let mut key = res.shader_key(program, Uniforms::default(), self.projection_variant);
            for (define, enabled) in [
                (FEATURE_ROWS_DEFINE, has_rows),
                (ROUNDED_CORNERS_DEFINE, bucket.rounds_corners),
                (FEATURE_WORD_DEFINE, row_vertices && is_pulled(program)),
                ("TILE_CLIP", tile_clip),
            ] {
                if enabled {
                    key = key.with_define(programs::FILL.define(define));
                }
            }
            if has_rows {
                key = key.with_row_layout(row_layout_defines(binders, evaluated, self.pattern, outline));
            }
            key
        };
        let fill_shader = shader(res, self.fill_program, false, default_tile_clip);
        let outline_shader =
            do_outline.then(|| shader(res, self.outline_program, true, default_tile_clip && !hardware_line_outline));

        let opaque = self.opaque && uniform_paint;
        let (fill_depth, outline_sub_layer) = if self.pattern {
            (DepthMaskType::ReadWrite, SubLayer::L2)
        } else {
            (fill_depth(opaque), if self.outline_is_fill_color { SubLayer::L2 } else { SubLayer::L0 })
        };
        if fill_vertex_count == 0 {
            return None;
        }

        let atlases = Some(tile_bucket.atlas_textures()).filter(|atlases| self.pattern && atlases.icon().is_some());
        let atlases = atlases.map(|atlases| AtlasBinding::pattern(atlases, IMAGE_SLOT, true));

        let fill = (!bucket.triangles.is_empty()).then(|| bucket_indexes(geometry, &bucket.triangles)).flatten();
        let fill = fill.map(|indexes| {
            // The fill and a line outline read the same attributes.
            let fill_geometry = FillGeometry {
                vertices: vertices.clone(),
                vertex_count: fill_vertex_count,
                instances: None,
                mode: DrawMode::Triangles(),
                indexes,
                ranges: bucket.triangle_segments.iter().map(SegmentBase::range).collect(),
            };
            let fill_color_mode = fill_color_mode(opaque);
            let mut draw = FillDraw::new(
                res,
                fill_shader,
                fill_color_mode,
                SubLayer::L1,
                fill_depth,
                fill_geometry,
                atlases.as_ref(),
            );
            draw.rows = has_rows;
            draw
        });

        // The bucket's lines, or a quad for each vertex, from it to its
        // outline end.
        let outline = outline_shader.filter(|_| !bucket.basic_line_segments.is_empty()).and_then(|shader| {
            if let Some(indexes) = self.pulled_indexes {
                let quad_geometry = FillGeometry {
                    vertices: Vec::new(),
                    vertex_count: 4 * fill_vertex_count,
                    instances: None,
                    mode: DrawMode::Triangles(),
                    indexes: indexes.clone(),
                    ranges: pulled_quads_ranges(fill_vertex_count),
                };
                let mut draw = FillDraw::new(
                    res,
                    shader,
                    color_mode,
                    outline_sub_layer,
                    DepthMaskType::ReadOnly,
                    quad_geometry,
                    atlases.as_ref(),
                );
                draw.rows = has_rows;
                draw.mesh.read_as_storage(res, OUTLINE_VERTICES_ID, Some(vertex_buffer.clone()?));
                draw.mesh.read_as_storage(res, OUTLINE_ENDS_ID, Some(bucket_vertices(geometry, &bucket.outline_ends)?));
                Some(draw)
            } else if let Some(quad) = self.outline_quad {
                // A segment's feature is its start's.
                let mut instances: Vec<VertexBinding> = Vec::new();
                if let Some(starts) = &vertex_buffer {
                    instances.push(if row_vertices {
                        VertexBinding::new(starts, size_of::<FillRowVertex>() as u32, ROW_OUTLINE_POS)
                    } else {
                        VertexBinding::new(starts, size_of::<FillLayoutVertex>() as u32, OUTLINE_POS)
                    });
                }
                if let Some(ends) = bucket_vertices(geometry, &bucket.outline_ends) {
                    instances.push(VertexBinding::new(&ends, size_of::<FillLayoutVertex>() as u32, OUTLINE_END));
                }
                if bucket.rounds_corners {
                    let stride = size_of::<FillArcVertex>() as u32;
                    for (attributes, arcs) in
                        [(OUTLINE_POS_ARC, &bucket.arcs), (OUTLINE_END_ARC, &bucket.outline_end_arcs)]
                    {
                        if let Some(arcs) = bucket_vertices(geometry, arcs) {
                            instances.push(VertexBinding::new(&arcs, stride, attributes));
                        }
                    }
                }
                let quad_geometry = FillGeometry {
                    vertices: vec![quad.vertices.clone()],
                    vertex_count: quad.vertex_count,
                    instances: Some(instances),
                    mode: DrawMode::TriangleStrip(),
                    indexes: quad.indexes.clone(),
                    ranges: vec![crate::layers::fill::fill_outline_segment(fill_vertex_count).range()],
                };
                let mut draw = FillDraw::new(
                    res,
                    shader,
                    color_mode,
                    outline_sub_layer,
                    DepthMaskType::ReadOnly,
                    quad_geometry,
                    atlases.as_ref(),
                );
                draw.rows = has_rows;
                Some(draw)
            } else {
                let line_geometry = FillGeometry {
                    vertices: vertices.clone(),
                    vertex_count: fill_vertex_count,
                    instances: None,
                    mode: DrawMode::Lines(LINE_WIDTH),
                    indexes: bucket_indexes(geometry, &bucket.basic_lines)?,
                    ranges: bucket.basic_line_segments.iter().map(SegmentBase::range).collect(),
                };
                let mut draw = FillDraw::new(
                    res,
                    shader,
                    color_mode,
                    outline_sub_layer,
                    DepthMaskType::ReadOnly,
                    line_geometry,
                    atlases.as_ref(),
                );
                draw.rows = has_rows;
                Some(draw)
            }
        });

        let tile = (fill.is_some() || outline.is_some()).then_some(FillTile {
            pattern: self.pattern,
            uniform_paint,
            opaque,
            hardware_line_outline,
            fill,
            outline,
        })?;
        bind_tile_rows(res, &tile, geometry, binders);
        Some(tile)
    }
}

/// The defines that bake a draw's row layout into its pipeline: the quads
/// of a row of `binders`, and where each property of `evaluated` that the
/// draw reads and that varies by feature has its values (`ROW_<NAME>`, as the
/// shaders' `row_constants` name them), for the fill or the `outline`, with
/// or without a `pattern`. A property without one takes the layer's value.
fn row_layout_defines(
    binders: &FillBinders,
    evaluated: &FillPaintProperties<PossiblyEvaluated>,
    pattern: bool,
    outline: bool,
) -> RowLayout {
    let rows = &binders.interleaved_vertex_buffer;
    let pattern_constant = evaluated.fill_pattern.is_constant();
    let opacity = ("OPACITY", row_offset(&binders.fill_opacity, rows, evaluated.fill_opacity.is_constant()));
    let color = ("COLOR", row_offset(&binders.fill_color, rows, evaluated.fill_color.is_constant()));
    let translate = ("TRANSLATE", row_offset(&binders.fill_translate, rows, evaluated.fill_translate.is_constant()));
    let offsets = if pattern {
        vec![
            opacity,
            color,
            translate,
            // A feature's pattern is its place in the atlas and its pixel
            // ratio.
            ("PATTERN", row_offset_of(&binders.fill_pattern, rows, pattern_constant, 0)),
            ("PATTERN_PIXEL_RATIO", row_offset_of(&binders.fill_pattern, rows, pattern_constant, 2)),
        ]
    } else if outline {
        let outline_constant = evaluated.fill_outline_color.is_constant();
        vec![opacity, translate, ("OUTLINE_COLOR", row_offset(&binders.fill_outline_color, rows, outline_constant))]
    } else {
        vec![opacity, color, translate]
    };
    std::iter::once(("QUADS", row_quads(rows)))
        .chain(offsets.into_iter().filter(|&(_, offset)| offset != NOT_IN_ROW))
        .collect()
}

/// Makes the rows of `binders`, the rows of a layer's values in a bucket of
/// `geometry`, what the draws of `tile` that read rows read: one storage
/// buffer or texture for them all ([`bind_rows`]).
fn bind_tile_rows(res: &mut Resources<'_>, tile: &FillTile, geometry: &BucketGeometry, binders: &FillBinders) {
    let rows = &binders.interleaved_vertex_buffer;
    let feature_state = binders.depends_on_feature_state();
    let mut draws = [&tile.fill, &tile.outline].into_iter().flatten().filter(|draw| draw.rows);
    let Some(first) = draws.next() else {
        return;
    };
    if reads_row_buffer(res.caps()) {
        let buffer = paint_vertices(res, geometry, rows, feature_state);
        for draw in std::iter::once(first).chain(draws) {
            let id = if is_pulled(draw.mesh.program()) { PULLED_FEATURE_ROWS_ID } else { FEATURE_ROWS_ID };
            draw.mesh.read_as_storage(res, id, buffer.clone());
        }
    } else {
        bind_rows(res, &first.mesh, geometry, rows, feature_state, FEATURE_ROWS_ID, FEATURE_ROWS_SLOT);
        let texture = first.mesh.texture(res, FEATURE_ROWS_SLOT).cloned();
        for draw in draws {
            draw.mesh.set_texture(res, FEATURE_ROWS_SLOT, texture.as_ref());
        }
    }
}

pub(crate) struct RenderFillLayer {
    /// The instanced outlines' quad (`crate::layers::fill::fill_outline_vertices`),
    /// from the first tile the layer builds them for.
    outline_quad: Option<OutlineQuad>,
    /// The triangles of the pulled outlines' quads
    /// ([`Resources::quad_indexes`]), from the first tile the layer builds
    /// them for.
    pulled_indexes: Option<IndexBuffer>,
}

/// The layer, tile, bucket and binders shared across a tile's fill and
/// outline uniform computations.
struct FillTileUniforms<'a, 't> {
    layer_id: &'a str,
    layer: &'a EvaluatedLayer<Fill>,
    tile_id: UnwrappedTileID,
    bucket: TileData<'t, RenderFillLayer>,
    binders: &'t FillBinders,
    pattern: bool,
}

impl FillTileUniforms<'_, '_> {
    /// The blocks and the projection of `draw`, the fill or the `outline`:
    /// its matrix and the interpolation of the layer's values, and for a
    /// pattern, where the pattern is in the tile's atlas, whose texture `res`
    /// has. `None` for a pattern while the tile has no atlas.
    fn build(
        &self,
        draw: &FillDraw,
        outline: bool,
        frame: &LayerFrame<'_>,
        res: &Resources<'_>,
    ) -> Option<(FillBlocks, ProjectionUBO)> {
        let evaluated = &self.layer.paint;
        let binders = self.binders;
        let zoom = frame.view.zoom() as f32;
        let tile_id = self.tile_id;
        // An expression can evaluate below the property's minimum of 0.
        let corner_distance = (f64::from(evaluated.fill_rounded_corner_distance.uniform().max(0.0))
            * self.bucket.bucket.units_per_meter) as f32;

        let projection = tile_projection_ubo(
            &tile_id,
            frame,
            TileTransform {
                // A draw that reads each feature's translation moves its
                // fills in the shaders. One laid out before the layer's came
                // to differ by feature moves them by the value it came from
                // (`Evaluated::uniform`).
                translate: if draw.translate_in_row { [0.0; 2] } else { *evaluated.fill_translate.uniform() },
                anchor: *evaluated.fill_translate_anchor.uniform(),
                ..TileTransform::NONE
            },
        );
        let matrix = projection.fallback_matrix;
        let translate_t = binders.fill_translate.interpolation_factor(zoom);

        if !self.pattern {
            let blocks = if outline {
                FillBlocks::Outline(FillOutlineDrawableUBO {
                    matrix,
                    outline_color_t: binders.fill_outline_color.interpolation_factor(zoom),
                    opacity_t: binders.fill_opacity.interpolation_factor(zoom),
                    corner_distance,
                    translate_t,
                })
            } else {
                FillBlocks::Fill(FillDrawableUBO {
                    matrix,
                    color_t: binders.fill_color.interpolation_factor(zoom),
                    opacity_t: binders.fill_opacity.interpolation_factor(zoom),
                    corner_distance,
                    translate_t,
                })
            };
            return Some((blocks, projection));
        }

        // Where the tile is in pixels at the nearest integer zoom, which the
        // pattern is laid out over.
        let state = frame.view;
        let int_zoom = state.integer_zoom();
        let tile_ratio = 1.0f32 / tile_id.pixels_to_tile_units(1.0, f32::from(int_zoom));
        let (pixel_coord_upper, pixel_coord_lower) = pattern_pixel_coord(&tile_id, int_zoom);
        let drawable = FillPatternDrawableUBO {
            matrix,
            pixel_coord_upper,
            pixel_coord_lower,
            tile_ratio,
            pattern_from_t: binders.fill_pattern.interpolation_factor(zoom).0,
            pattern_to_t: binders.fill_pattern.interpolation_factor(zoom).0,
            opacity_t: binders.fill_opacity.interpolation_factor(zoom),
            color_t: binders.fill_color.interpolation_factor(zoom),
            corner_distance,
            translate_t,
            pad3: 0.0,
        };

        let faded = evaluated.fill_pattern.faded();
        let tlbr = |id: &str| self.bucket.pattern(id).map_or([0.0; 4], |position| position.tlbr().map(f32::from));
        let pixel_ratio = |id: &str| self.bucket.pattern(id).map_or(1.0, |position| position.pixel_ratio);
        let texture_size =
            draw.mesh.texture(res, IMAGE_SLOT).map(|texture| res.texture_size(texture)).unwrap_or_default();
        // A pattern has nothing to sample before its tile has an atlas, and
        // the shaders divide by the atlas size.
        if texture_size.width == 0 || texture_size.height == 0 {
            return None;
        }
        let tile_props = FillPatternTilePropsUBO {
            pattern_from: tlbr(faded.from.id()),
            pattern_to: tlbr(faded.to.id()),
            texsize: [texture_size.width as f32, texture_size.height as f32],
            sdf: if self.bucket.bucket.is_sdf_pattern(self.layer_id) { 1.0 } else { 0.0 },
            pixel_ratio_from: pixel_ratio(faded.from.id()),
            pixel_ratio_to: pixel_ratio(faded.to.id()),
            pad1: 0.0,
            pad2: 0.0,
            pad3: 0.0,
        };
        Some((FillBlocks::Pattern(drawable, tile_props), projection))
    }
}

impl RenderFillLayer {
    /// The block of the layer's values that its draws share.
    fn props(layer: &EvaluatedLayer<Fill>) -> FillEvaluatedPropsUBO {
        let evaluated = &layer.paint;
        FillEvaluatedPropsUBO {
            color: evaluated.fill_color.uniform_or(&FillPaintProperties::default_fill_color()).to_premultiplied(),
            outline_color: evaluated
                .fill_outline_color
                .uniform_or(&FillPaintProperties::default_fill_outline_color())
                .to_premultiplied(),
            opacity: evaluated.fill_opacity.uniform_or(&FillPaintProperties::default_fill_opacity()),
            fade: layer.crossfade.t,
            from_scale: layer.crossfade.from_scale,
            to_scale: layer.crossfade.to_scale,
        }
    }
}

impl Layer for RenderFillLayer {
    type Style = Fill;
    type Input = Features<PatternLayout<FillLayoutSpec>>;
    const RETAIN_DRAWS: bool = true;
    fn crossfades(values: &LayerValues<Fill>) -> bool {
        !values.transitioning.fill_pattern.is_undefined() || values.transitioning.fill_pattern.has_transition()
    }

    fn query_radius(data: TileData<'_, RenderFillLayer>, layer: &EvaluatedLayer<Fill>) -> f32 {
        let binders = data.bucket.paint_property_binders.get(&layer.style.id);
        crate::layers::translate_padding(
            &layer.paint.fill_translate,
            binders.and_then(|b| b.fill_translate.statistics.max()),
        )
    }
    type Tile = FillTile;
    const TERRAIN: OnTerrain = OnTerrain::Drapes;

    fn new(_values: &LayerValues<Fill>) -> Self {
        RenderFillLayer { outline_quad: None, pulled_indexes: None }
    }

    /// An undefined outline color is the fill color. The layer draws in the
    /// opaque pass too where it is opaque, and a drape by the map's bearing
    /// where it is translated in the viewport.
    fn evaluate(&mut self, cx: EvaluateCx<'_, Self>) -> Evaluation {
        let evaluated = &mut cx.evaluated.paint;
        if cx.values.transitioning.fill_outline_color.is_undefined() {
            evaluated.fill_outline_color = evaluated.fill_color.clone();
        }
        let opaque = fills_opaque(!cx.values.transitioning.fill_pattern.is_undefined(), evaluated);
        let shows = *evaluated.fill_layer_opacity.uniform() > 0.0;
        let evaluation = if shows && opaque {
            Evaluation::OPAQUE
        } else if shows {
            Evaluation::TRANSLUCENT
        } else {
            Evaluation::NONE
        };
        let drapes_by_bearing = shows
            && *evaluated.fill_translate_anchor.uniform() == TranslateAnchorType::Viewport
            && crate::layers::translates(&evaluated.fill_translate);
        let drapes_by_zoom = shows
            && (!cx.values.transitioning.fill_pattern.is_undefined()
                || crate::layers::translates(&evaluated.fill_translate)
                || (evaluated.fill_color.dependencies()
                    | evaluated.fill_outline_color.dependencies()
                    | evaluated.fill_opacity.dependencies())
                .intersects(Dependency::ZOOM));
        Evaluation { drapes_by_bearing, drapes_by_zoom, ..evaluation }
    }

    /// The fills' shader and the outlines', where they draw, of the
    /// variant that reads the constant paint values from uniforms.
    fn shaders(&self, cx: &mut ShadersCx<'_, '_, Self>) {
        let paint = &cx.values.evaluated.paint;
        let pattern = !cx.values.transitioning.fill_pattern.is_undefined();
        let rounds_corners = rounds_corners(&cx.values.style);
        let outlines = Outlines::of(&cx.res, pattern, rounds_corners, false);
        let (fill_program, outline_program) = fill_programs(pattern, outlines, false);
        let projection = cx.projection;
        let key = |res: &mut Resources<'_>, program, lines: bool| {
            let mut key = res.shader_key(program, Uniforms::default(), projection);
            key.set_define(programs::TILE_CLIP, !lines && shader_tile_clip(res.caps(), projection));
            key.set_define(programs::FILL.define(ROUNDED_CORNERS_DEFINE), rounds_corners);
            key
        };
        let outline_is_fill_color = cx.values.transitioning.fill_outline_color.is_undefined();
        let do_outline = *paint.fill_antialias.uniform() && (!pattern || outline_is_fill_color);
        let fill = key(&mut cx.res, fill_program, false);
        cx.add(fill);
        let lines = outlines == Outlines::Lines;
        if !shader_tile_clip(cx.res.caps(), cx.projection) || (do_outline && lines) {
            cx.add_clip_masks();
        }
        if do_outline {
            let outline = key(&mut cx.res, outline_program, lines);
            cx.add(outline);
        }
        if Composite::of(*paint.fill_layer_opacity.uniform(), *paint.fill_layer_blend.uniform()).is_some() {
            cx.add_composite();
        }
    }

    /// The draws of a tile's fill and outline, if its bucket has any to
    /// draw.
    fn tile(
        &mut self,
        cx: &mut TileCx<'_, '_, Self>,
        tile: FrameTile<'_, RenderFillLayer>,
        _data: TileData<'_, RenderFillLayer>,
        _previous: Option<FillTile>,
    ) -> Option<FillTile> {
        let render_data = tile.data_for_pass(Pass::Translucent)?;
        let binders = render_data.bucket.paint_property_binders.get(&cx.base.style.base().id)?;
        let pattern = !cx.values.transitioning.fill_pattern.is_undefined();
        let has_rows = binders.interleaved_vertex_buffer.stride > 0;
        let outlines = Outlines::of(&cx.res, pattern, render_data.bucket.rounds_corners, has_rows);
        // The outlines draw as lines, or as quads on a device that draws no
        // `LINE_WIDTH` lines and rasterizes on the GPU.
        let row_buffer = has_rows && reads_row_buffer(cx.res.caps());
        let (fill_program, outline_program) = fill_programs(pattern, outlines, row_buffer);

        if outlines == Outlines::Instanced && self.outline_quad.is_none() {
            self.outline_quad = Some(OutlineQuad::new(&mut cx.res));
        }
        if outlines == Outlines::Pulled && self.pulled_indexes.is_none() {
            self.pulled_indexes = Some(cx.res.quad_indexes());
        }

        let mut builder = TileBuilder {
            fill_program,
            outline_program,
            pattern,
            outline_is_fill_color: cx.values.transitioning.fill_outline_color.is_undefined(),
            projection_variant: cx.base.projection_variant,
            outline_quad: self.outline_quad.as_ref().filter(|_| outlines == Outlines::Instanced),
            pulled_indexes: self.pulled_indexes.as_ref().filter(|_| outlines == Outlines::Pulled),
            opaque: fills_opaque(pattern, &cx.values.evaluated.paint),
        };
        builder.build(&mut cx.res, render_data, binders, &render_data.layer.paint)
    }

    /// Pushes the frame's draws of the layer, those of each of its tiles.
    fn prepare(
        &mut self,
        cx: &mut PrepareCx<'_, '_, Self>,
        render_tiles: &[FrameTile<'_, RenderFillLayer>],
        out: &mut Draws,
    ) {
        let layer_id = cx.base.style.base().id.as_str();
        let layer = &*cx.values.evaluated;
        let tile_clip = cx.res.caps().shader_tile_clip
            && !cx.frame.is_drape()
            && !cx.frame.view.is_globe()
            && !cx.frame.terrain
            && !cx.has_clip_occluders()
            && crate::layers::tiles_are_disjoint(render_tiles.iter().map(|tile| tile.draw_id().to_unwrapped()));
        for &tile in render_tiles {
            let tile_id = tile.draw_id();
            let Some(render_data) = tile.data_for_pass(Pass::Translucent) else {
                continue;
            };
            let bucket = render_data.bucket;
            let Some(binders) = bucket.paint_property_binders.get(layer_id) else {
                continue;
            };
            let Some((changes, cached)) = cx.tiles.take_changes(&tile.id()) else {
                continue;
            };
            let res = &mut cx.res;
            // The fill turns opaque or translucent with the frame's values
            // when the mesh reads color and opacity from uniforms.
            cached.update_opaque(res, &layer.paint);
            // Feature state rewrote rows of the layer's values.
            if changes.paint && binders.interleaved_vertex_buffer.stride > 0 {
                bind_tile_rows(res, cached, render_data.geometry(), binders);
            }

            let uniforms = FillTileUniforms {
                layer_id,
                layer,
                tile_id: tile_id.to_unwrapped(),
                bucket: render_data,
                binders,
                pattern: cached.pattern,
            };
            let tile_draws = [
                (&cached.fill, false, cached.opaque, tile_clip),
                (&cached.outline, true, false, tile_clip && !cached.hardware_line_outline),
            ];
            for (draw, outline, opaque, draw_tile_clip) in tile_draws {
                let Some(draw) = draw else {
                    continue;
                };
                draw.mesh.set_shader_define(&mut cx.res, programs::TILE_CLIP, draw_tile_clip);
                let Some((blocks, projection)) = uniforms.build(draw, outline, cx.frame, &cx.res) else {
                    continue;
                };
                // The draws draw in the order their meshes were made.
                let tile_draw = Draw {
                    order: draw.mesh.seq(),
                    opaque,
                    depth: Depth::Layer { sub_layer: draw.sub_layer, mask: draw.depth },
                    clip: !draw_tile_clip,
                };
                if let Some(atlases) = &draw.atlases {
                    atlases.bind(&draw.mesh, &mut cx.res, cx.frame);
                }
                blocks.push(out.main(), &draw.mesh, tile_id, &projection, tile_draw);
            }
        }

        let group = out.main();
        group.composite(Composite::of(
            *layer.paint.fill_layer_opacity.uniform(),
            *layer.paint.fill_layer_blend.uniform(),
        ));
        group.block(&Self::props(layer));
    }

    // query
    fn hit(
        &self,
        values: &LayerValues<Fill>,
        region: &QueryRegion<'_>,
        feature: &dyn mln_style::feature::GeometryTileFeature,
        geometry: &mln_style::feature::GeometryCollection,
        feature_state: &mln_style::feature::FeatureState,
    ) -> Hit {
        let evaluated = &values.evaluated.paint;
        // The feature's translation, which may be its own.
        let translate = evaluated.fill_translate.evaluate_shown(&EvaluationContext::with_zoom_feature_state(
            region.view.zoom(),
            Some(feature),
            Some(feature_state),
        ));
        let translated_query_geometry = mln_engine::query::translate_query_geometry(
            region.geometry,
            translate,
            *evaluated.fill_translate_anchor.uniform(),
            -region.view.bearing_rad() as f32,
            region.pixels_to_tile_units,
        );

        mln_engine::geo::intersection_tests::polygon_intersects_multi_polygon(
            translated_query_geometry.as_ref().unwrap_or(region.geometry),
            geometry,
        )
        .into()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use mln_engine::draw::{DrawRange, Pass, Resources, SubLayer, Uniforms};
    use mln_engine::layer::EvaluatedLayer;
    use mln_gfx::projection_variant::ProjectionVariant;
    use mln_gfx::{DepthMaskType, DrawMode};
    use mln_style::StyleValue as _;
    use mln_style::conversion::{Convertible, Error as ConversionError};
    use mln_style::layer::{LayerStyle, convert_layer};
    use mln_style::layers::Fill;
    use mln_style::property::evaluation::PropertyEvaluationParameters;

    use super::{FillDraw, FillGeometry, FillTile, RenderFillLayer, fill_color_mode, fills_opaque};
    use crate::layers::fill::programs;
    use crate::layers::test_support::with_resources;

    /// The values at `zoom` of a fill layer with the paint properties
    /// `paint`, as the renderer evaluates them.
    fn evaluate(paint: &serde_json::Value, zoom: f64) -> Arc<EvaluatedLayer<Fill>> {
        let json = serde_json::json!({"type": "fill", "id": "fill", "source": "s", "paint": paint});
        let mut error = ConversionError::default();
        let layer = convert_layer(crate::registry().style(), &Convertible::from(&json), &mut error)
            .unwrap_or_else(|| panic!("{}", error.message));
        let style = LayerStyle::<Fill>::recover(layer.style()).expect("a fill layer");
        mln_engine::bench::evaluate::<RenderFillLayer>(style, &PropertyEvaluationParameters::new(zoom))
    }

    /// Whether the layer `values` draws in the opaque pass and its fills
    /// draw opaque.
    fn opaque(values: &EvaluatedLayer<Fill>) -> (bool, bool) {
        let pattern = !values.style.paint.fill_pattern.value.is_undefined();
        (values.render_passes.contains(Pass::Opaque), fills_opaque(pattern, &values.paint))
    }

    // Only a layer of one opaque color, drawn straight onto the frame, draws
    // in the opaque pass: a layer composite blends a layer's draws in the
    // translucent pass.
    #[test]
    fn a_fill_draws_opaque_where_it_covers_what_is_under_it() {
        use serde_json::json;
        assert_eq!(opaque(&evaluate(&json!({}), 10.0)), (true, true));
        assert_eq!(opaque(&evaluate(&json!({"fill-color": "red"}), 10.0)), (true, true));
        assert_eq!(opaque(&evaluate(&json!({"fill-color": "rgba(255, 0, 0, 0.5)"}), 10.0)), (false, false));
        assert_eq!(opaque(&evaluate(&json!({"fill-opacity": 0.5}), 10.0)), (false, false));
        assert_eq!(opaque(&evaluate(&json!({"fill-color": ["to-color", ["get", "c"]]}), 10.0)), (false, false));
        assert_eq!(opaque(&evaluate(&json!({"fill-opacity": ["get", "o"]}), 10.0)), (false, false));
        assert_eq!(opaque(&evaluate(&json!({"fill-pattern": "dots"}), 10.0)), (false, false));
        assert_eq!(opaque(&evaluate(&json!({"fill-layer-opacity": 0.5}), 10.0)), (false, false));
        assert_eq!(opaque(&evaluate(&json!({"fill-layer-blend": "multiply"}), 10.0)), (false, false));
        assert_eq!(
            opaque(&evaluate(&json!({"fill-layer-opacity": 1, "fill-layer-blend": "normal"}), 10.0)),
            (true, true)
        );
    }

    /// A tile's fill, without a pattern, of one triangle, built `opaque` or
    /// not, reading `color` and `opacity` from the layer's block
    /// (`uniform_paint`) or its features' rows.
    fn fill_tile(res: &mut Resources<'_>, uniform_paint: bool, opaque: bool) -> FillTile {
        let shader = res.shader_key(&programs::FILL, Uniforms::default(), ProjectionVariant::Mercator);
        let geometry = FillGeometry {
            vertices: Vec::new(),
            vertex_count: 3,
            instances: None,
            mode: DrawMode::Triangles(),
            indexes: res.indexes(&[0, 1, 2]),
            ranges: vec![DrawRange::indexes(0)],
        };
        let depth = super::fill_depth(opaque);
        let fill = FillDraw::new(res, shader, fill_color_mode(opaque), SubLayer::L1, depth, geometry, None);
        FillTile {
            pattern: false,
            uniform_paint,
            opaque,
            hardware_line_outline: false,
            fill: Some(fill),
            outline: None,
        }
    }

    // A tile's fill keeps drawing as the layer's values say from frame to
    // frame, as a zoom carries its opacity across 1 and back, or a change
    // of its layer opacity puts it in a layer composite. A tile whose mesh
    // reads its features' rows stays translucent even when the layer's
    // values are opaque.
    #[test]
    fn a_tile_fill_follows_the_layer_across_opaque_and_translucent() {
        use serde_json::json;
        let fading = json!({"fill-opacity": ["interpolate", ["linear"], ["zoom"], 10, 0.5, 12, 1]});
        let frames = [
            (&fading, 10.0, false),
            (&fading, 12.0, true),
            (&fading, 11.0, false),
            (&fading, 13.0, true),
            (&json!({"fill-layer-opacity": 0.5}), 13.0, false),
            (&json!({}), 13.0, true),
            (&json!({"fill-layer-blend": "screen"}), 13.0, false),
        ];
        with_resources(|res| {
            let mut tile = fill_tile(res, true, false);
            for (paint, zoom, expected) in frames {
                let values = evaluate(paint, zoom);
                tile.update_opaque(res, &values.paint);
                let fill = tile.fill.as_ref().expect("the fill");
                let depth = if expected { DepthMaskType::ReadWrite } else { DepthMaskType::ReadOnly };
                assert_eq!((tile.opaque, fill.depth), (expected, depth), "{paint} at {zoom}");
            }

            // A tile that reads its features' rows stays translucent even
            // while the layer's values are opaque.
            let mut data_driven = fill_tile(res, false, false);
            let values = evaluate(&json!({}), 13.0);
            data_driven.update_opaque(res, &values.paint);
            let fill = data_driven.fill.as_ref().expect("the fill");
            assert!(!data_driven.opaque);
            assert_eq!(fill.depth, DepthMaskType::ReadOnly);
        });
    }
}
