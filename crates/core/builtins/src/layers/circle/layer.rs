use mln_engine::draw::ground::{FrameGround, height_binding};
use mln_engine::draw::projection::{TileTransform, globe_extrude_scale, tile_projection_ubo};
use mln_engine::draw::rows::{
    FEATURE_ROWS_DEFINE, FeatureRowVertex, NOT_IN_ROW, RowLayout, bind_rows, reads_row_buffer, row_offset, row_quads,
};
use mln_engine::draw::{
    Draw, DrawRange, Draws, LayerFrame, Mesh, MeshDesc, Pass, RenderTile, Textures, Uniforms, VertexBinding,
};
use mln_engine::layer::binders::PaintBinders as _;
use mln_engine::layer::{
    EvaluateCx, EvaluatedLayer, Evaluation, Features, FrameTile, Hit, Layer, LayerValues, OnTerrain, PrepareCx,
    QueryRegion, ShadersCx, TileCx, TileData, bucket_indexes, bucket_vertices,
};
use mln_engine::tile::OverscaledTileID;
use mln_gfx::shaders::bindings::{TextureSlot, VerticesBinding};
use mln_gfx::shaders::layer_ubo::ProjectionUBO;
use mln_gfx::{ColorMode, CullFaceMode, DrawMode};
use mln_style::color::Color;
use mln_style::expression::EvaluationContext;
use mln_style::geometry::Point;
use mln_style::layers::Circle;
use mln_style::layers::circle_layer_properties::CirclePaintProperties;
use mln_style::property::stage::PossiblyEvaluated;
use mln_style::types::{AlignmentType, CirclePitchScaleType};

use crate::layers::circle::bucket::{CircleBinders, CircleLayoutVertex};
use crate::layers::circle::layout::CircleLayout;
use crate::layers::circle::programs;
use crate::layers::circle::ubo::{CircleDrawableUBO, CircleEvaluatedPropsUBO};
use crate::layers::compare_sort_keys;
use crate::layers::point_grid::{
    GRID_VERTICES, MAX_QUAD_SAG_PX, PointDraw, PointGridTemplate, needs_globe_grid, per_quad,
};
use crate::layers::segments::SegmentBase;

/// The slots of the programs' textures that the draws bind.
const GROUND_DEPTH_SLOT: TextureSlot = programs::CIRCLE.texture_slot("ground_depth");
const _: () = assert!(programs::CIRCLE_ROW_BUFFER.texture_slot("ground_depth").index() == GROUND_DEPTH_SLOT.index());
const _: () = assert!(programs::CIRCLE_GRID.texture_slot("ground_depth").index() == GROUND_DEPTH_SLOT.index());
const _: () =
    assert!(programs::CIRCLE_GRID_ROW_BUFFER.texture_slot("ground_depth").index() == GROUND_DEPTH_SLOT.index());
const FEATURE_ROWS_SLOT: TextureSlot = programs::CIRCLE.texture_slot("feature_rows");
const _: () = assert!(programs::CIRCLE_GRID.texture_slot("feature_rows").index() == FEATURE_ROWS_SLOT.index());

/// The id of the storage buffer of the rows, which the quads' and the
/// grids' programs share.
const FEATURE_ROWS_ID: VerticesBinding = programs::CIRCLE_ROW_BUFFER.vertices_binding("featureRows");
const _: () =
    assert!(programs::CIRCLE_GRID_ROW_BUFFER.vertices_binding("featureRows").index() == FEATURE_ROWS_ID.index());

/// The pass the layer's draws draw in.
const RENDER_PASS: Pass = Pass::Translucent;

// query
/// Where `p`, in tile units, `elevation` meters up, shows in the view of
/// `region`, in whole pixels from its bottom left.
fn project_point(region: &QueryRegion<'_>, p: Point<f64>, elevation: f64) -> mln_style::feature::GeometryCoordinate {
    let pos = region.viewport_point(p, elevation);
    mln_style::feature::GeometryCoordinate::new(pos.x as i16, pos.y as i16)
}

/// `screen`, points from the top left of a view of `size`, in pixels from
/// its bottom left.
fn viewport_geometry(
    screen: &[mln_engine::geo::ScreenCoordinate],
    size: mln_style::size::Size,
) -> mln_style::feature::GeometryCoordinates {
    let height = f64::from(size.height);
    screen.iter().map(|p| mln_style::feature::GeometryCoordinate::new(p.x as i16, (height - p.y) as i16)).collect()
}

/// The variant define of a key whose draw reads the values that vary by
/// feature from its own row, in its block, rather than from each feature's.
const ROW_INLINE_DEFINE: &str = "ROW_INLINE";

/// A tile's draws of its circles, and where it reads the values that vary by
/// feature.
pub(crate) struct CircleTile {
    draw: PointDraw,
    rows: CircleRows,
    /// Whether the draw reads each feature's translation from its row
    /// (`ROW_TRANSLATE`), rather than moving all of them by the layer's.
    translate_in_row: bool,
}

/// Where a circle draw reads the paint values that vary by feature.
#[derive(Clone, Copy, PartialEq)]
enum CircleRows {
    /// None vary: it reads the layer's.
    None,
    /// From each feature's row of the bucket's rows.
    Table,
    /// From one row of its own, in its block, where every feature of the
    /// tile has the same values: the row's two quads.
    Inline([[f32; 4]; 2]),
}

/// Where a draw over `binders` reads the values of `evaluated` that vary by
/// feature now, and the defines that bake its row layout into its pipeline:
/// `ROW_<NAME>`, where each such property's values are, as the shaders'
/// `row_constants` name them, and of a table, `ROW_QUADS`, the quads of a
/// row. A property without one takes the layer's value.
///
/// Where every one of them has the same values for every feature of the
/// tile, and they fit in two quads, the draw holds them itself, laid out
/// anew: colors first, each a quad, then numbers, two to a quad.
fn circle_rows(
    binders: &CircleBinders,
    evaluated: &CirclePaintProperties<PossiblyEvaluated>,
) -> (CircleRows, RowLayout) {
    let rows = &binders.interleaved_vertex_buffer;
    if rows.stride == 0 {
        return (CircleRows::None, Vec::new());
    }
    // Each property's name, the words of its values, where they are in the
    // bucket's rows, and the values every feature of the tile has, if they
    // all have the same; colors first.
    let table = [
        (
            "COLOR",
            4,
            row_offset(&binders.circle_color, rows, evaluated.circle_color.is_constant()),
            binders.circle_color.tile_value(),
        ),
        (
            "STROKE_COLOR",
            4,
            row_offset(&binders.circle_stroke_color, rows, evaluated.circle_stroke_color.is_constant()),
            binders.circle_stroke_color.tile_value(),
        ),
        (
            "TRANSLATE",
            4,
            row_offset(&binders.circle_translate, rows, evaluated.circle_translate.is_constant()),
            binders.circle_translate.tile_value(),
        ),
        (
            "RADIUS",
            2,
            row_offset(&binders.circle_radius, rows, evaluated.circle_radius.is_constant()),
            binders.circle_radius.tile_value(),
        ),
        (
            "BLUR",
            2,
            row_offset(&binders.circle_blur, rows, evaluated.circle_blur.is_constant()),
            binders.circle_blur.tile_value(),
        ),
        (
            "OPACITY",
            2,
            row_offset(&binders.circle_opacity, rows, evaluated.circle_opacity.is_constant()),
            binders.circle_opacity.tile_value(),
        ),
        (
            "STROKE_WIDTH",
            2,
            row_offset(&binders.circle_stroke_width, rows, evaluated.circle_stroke_width.is_constant()),
            binders.circle_stroke_width.tile_value(),
        ),
        (
            "STROKE_OPACITY",
            2,
            row_offset(&binders.circle_stroke_opacity, rows, evaluated.circle_stroke_opacity.is_constant()),
            binders.circle_stroke_opacity.tile_value(),
        ),
    ];
    let varying: Vec<_> = table.into_iter().filter(|&(_, _, offset, _)| offset != NOT_IN_ROW).collect();
    if varying.is_empty() {
        return (CircleRows::None, Vec::new());
    }
    if let Some((row, layout)) = inline_row(&varying) {
        return (CircleRows::Inline(row), layout);
    }
    let quads = std::iter::once(("QUADS", row_quads(rows)));
    let layout = varying.iter().map(|(name, _, offset, _)| (*name, *offset));
    (CircleRows::Table, quads.chain(layout).collect())
}

/// The draw's own row of the properties `varying`, each a name, the words
/// of its values, its offset in the bucket's rows and its tile value, and
/// the row's layout, where each has a tile value and they fit in two quads.
fn inline_row(varying: &[(&'static str, usize, u32, Option<[f32; 4]>)]) -> Option<([[f32; 4]; 2], RowLayout)> {
    let mut words = [0.0f32; 8];
    let mut layout = Vec::new();
    let mut next = 0;
    for &(name, size, _, value) in varying {
        words.get_mut(next..next + size)?.copy_from_slice(&value?[..size]);
        layout.push((name, next as u32));
        next += size;
    }
    let row = [[words[0], words[1], words[2], words[3]], [words[4], words[5], words[6], words[7]]];
    Some((row, layout))
}

/// A tile's draw that [`prepare`](Layer::prepare) pushes as draws of runs
/// of its segments.
struct TileDraw {
    mesh: Mesh,
    tile_id: OverscaledTileID,
    projection: ProjectionUBO,
    block: CircleDrawableUBO,
}

/// A segment of the draw of the tile at `tile` among a frame's
/// [`TileDraw`]s, and its sort key.
struct SortedSegment {
    sort_key: f32,
    tile: usize,
    segment: usize,
}

#[derive(Default)]
pub(crate) struct RenderCircleLayer {
    /// Shared 3 by 3 grid template instanced for large map-aligned circles on
    /// the globe, created on first use.
    grid: Option<PointGridTemplate>,
    /// The frame's tiles' draws and their segments, kept from frame to
    /// frame for their memory.
    tiles: Vec<TileDraw>,
    segments: Vec<SortedSegment>,
}

impl RenderCircleLayer {
    /// The block of the draw of `tile_id`, whose bucket's binders are
    /// `binders` and which reads the values that vary by feature as `rows`
    /// says, and each feature's translation from its row where
    /// `translate_in_row`, with the layer's values `layer`: its matrix, the
    /// scales of its circles' extrusion, the interpolation of the layer's
    /// values, and its own row; and its projection.
    fn uniforms(
        layer: &EvaluatedLayer<Circle>,
        tile_id: &OverscaledTileID,
        binders: &CircleBinders,
        rows: CircleRows,
        translate_in_row: bool,
        frame: &LayerFrame<'_>,
    ) -> (CircleDrawableUBO, ProjectionUBO) {
        let evaluated = &layer.paint;
        let zoom = frame.view.zoom() as f32;
        let tile_id = tile_id.to_unwrapped();
        let projection = tile_projection_ubo(
            &tile_id,
            frame,
            TileTransform {
                // A draw that reads each feature's translation moves its
                // circles in the shaders. One laid out before the layer's
                // came to differ by feature moves them by the value it came
                // from (`Evaluated::uniform`).
                translate: if translate_in_row { [0.0; 2] } else { *evaluated.circle_translate.uniform() },
                anchor: *evaluated.circle_translate_anchor.uniform(),
                ..TileTransform::NONE
            },
        );

        let pitch_with_map = *evaluated.circle_pitch_alignment.uniform() == AlignmentType::Map;
        let pixels_to_tile_units = tile_id.pixels_to_tile_units(1.0, zoom);
        let draw_ubo = CircleDrawableUBO {
            matrix: projection.fallback_matrix,
            extrude_scale: if pitch_with_map {
                [pixels_to_tile_units, pixels_to_tile_units]
            } else {
                frame.pixels_to_gl_units
            },
            color_t: binders.circle_color.interpolation_factor(zoom),
            radius_t: binders.circle_radius.interpolation_factor(zoom),
            blur_t: binders.circle_blur.interpolation_factor(zoom),
            opacity_t: binders.circle_opacity.interpolation_factor(zoom),
            stroke_color_t: binders.circle_stroke_color.interpolation_factor(zoom),
            stroke_width_t: binders.circle_stroke_width.interpolation_factor(zoom),
            stroke_opacity_t: binders.circle_stroke_opacity.interpolation_factor(zoom),
            globe_extrude_scale: globe_extrude_scale(frame.view, &tile_id),
            translate_t: binders.circle_translate.interpolation_factor(zoom),
            row_pad2: 0.0,
            inline_row: match rows {
                CircleRows::Inline(row) => row,
                CircleRows::None | CircleRows::Table => [[0.0; 4]; 2],
            },
        };
        (draw_ubo, projection)
    }

    /// The block of the layer's values that its draws share.
    fn props(layer: &EvaluatedLayer<Circle>) -> CircleEvaluatedPropsUBO {
        let evaluated = &layer.paint;
        CircleEvaluatedPropsUBO {
            color: evaluated.circle_color.uniform().to_premultiplied(),
            stroke_color: evaluated.circle_stroke_color.uniform().to_premultiplied(),
            radius: *evaluated.circle_radius.uniform(),
            blur: *evaluated.circle_blur.uniform(),
            opacity: *evaluated.circle_opacity.uniform(),
            stroke_width: *evaluated.circle_stroke_width.uniform(),
            stroke_opacity: *evaluated.circle_stroke_opacity.uniform(),
            scale_with_map: i32::from(*evaluated.circle_pitch_scale.uniform() == CirclePitchScaleType::Map),
            pitch_with_map: i32::from(*evaluated.circle_pitch_alignment.uniform() == AlignmentType::Map),
            pad1: 0.0,
        }
    }
}

impl Layer for RenderCircleLayer {
    type Style = Circle;
    type Input = Features<CircleLayout>;
    const RETAIN_DRAWS: bool = true;

    fn query_radius(data: TileData<'_, RenderCircleLayer>, layer: &EvaluatedLayer<Circle>) -> f32 {
        data.bucket.query_radius(layer)
    }
    type Tile = CircleTile;

    const TERRAIN: OnTerrain = OnTerrain::Stands { hides_behind_ground: true };

    fn new(_values: &LayerValues<Circle>) -> Self {
        RenderCircleLayer::default()
    }

    fn evaluate(&mut self, cx: EvaluateCx<'_, Self>) -> Evaluation {
        let evaluated = &cx.evaluated.paint;
        if (evaluated.circle_radius.constant_or(&1.0) > 0.0 || evaluated.circle_stroke_width.constant_or(&1.0) > 0.0)
            && (evaluated.circle_color.constant_or(&Color::black()).alpha() > 0.0
                || evaluated.circle_stroke_color.constant_or(&Color::black()).alpha() > 0.0)
            && (evaluated.circle_opacity.constant_or(&1.0) > 0.0
                || evaluated.circle_stroke_opacity.constant_or(&1.0) > 0.0)
        {
            Evaluation::TRANSLUCENT
        } else {
            Evaluation::NONE
        }
    }

    /// The circles' shader, of the variant that reads the constant paint
    /// values from uniforms.
    fn shaders(&self, cx: &mut ShadersCx<'_, '_, Self>) {
        let uniforms = CircleBinders::uniforms(&cx.values.evaluated.paint);
        let key = cx.res.shader_key(&programs::CIRCLE, uniforms, cx.projection);
        cx.add(key);
    }

    /// The draw of a tile's circles.
    fn tile(
        &mut self,
        cx: &mut TileCx<'_, '_, Self>,
        tile: FrameTile<'_, RenderCircleLayer>,
        _data: TileData<'_, RenderCircleLayer>,
        _previous: Option<CircleTile>,
    ) -> Option<CircleTile> {
        let render_data = tile.data_for_pass(RENDER_PASS)?;
        let bucket = render_data.bucket;
        let binders = bucket.paint_property_binders.get(&cx.base.style.base().id)?;
        let geometry = render_data.geometry();
        if bucket.vertices.is_empty() {
            return None;
        }
        let (vertices, indexes) =
            (bucket_vertices(geometry, &bucket.vertices)?, bucket_indexes(geometry, &bucket.triangles)?);
        let res = &mut cx.res;
        let (rows, layout) = circle_rows(binders, &render_data.layer.paint);
        let translate_in_row = layout.iter().any(|&(name, _)| name == "TRANSLATE");
        let mut vertex_bindings = vec![VertexBinding::of::<CircleLayoutVertex>(&vertices)];
        let program = if rows == CircleRows::Table && reads_row_buffer(res.caps()) {
            &programs::CIRCLE_ROW_BUFFER
        } else {
            &programs::CIRCLE
        };
        let mut shader = res.shader_key(program, Uniforms::default(), cx.base.projection_variant);
        match rows {
            CircleRows::None => {}
            CircleRows::Table => {
                let feature_rows = bucket_vertices(geometry, &bucket.feature_rows)?;
                vertex_bindings.push(VertexBinding::of::<FeatureRowVertex>(&feature_rows));
                shader = shader.with_define(programs::CIRCLE.define(FEATURE_ROWS_DEFINE));
            }
            CircleRows::Inline(_) => shader = shader.with_define(programs::CIRCLE.define(ROW_INLINE_DEFINE)),
        }
        shader = shader.with_row_layout(layout);
        let vertex_count = if bucket.segments.is_empty() { 0 } else { bucket.vertices.len() };
        let mesh = res.mesh(MeshDesc {
            shader,
            color_mode: ColorMode::alpha_blended(),
            cull_face_mode: CullFaceMode::disabled(),
            mode: DrawMode::Triangles(),
            vertices: vertex_bindings,
            vertex_count,
            instances: None,
            indexes,
            ranges: bucket.segments.iter().map(SegmentBase::range).collect(),
            textures: Textures::default(),
        });
        if rows == CircleRows::Table {
            bind_rows(
                res,
                &mesh,
                geometry,
                &binders.interleaved_vertex_buffer,
                binders.depends_on_feature_state(),
                FEATURE_ROWS_ID,
                FEATURE_ROWS_SLOT,
            );
        }
        Some(CircleTile { draw: PointDraw::new(mesh), rows, translate_in_row })
    }

    /// Pushes the frame's draws of the layer: the segments of all its tiles'
    /// draws in `circle-sort-key` order, so a circle draws over those of
    /// lower keys in every tile. Segments of one key draw in the tiles'
    /// order, and a run of one tile's segments in one draw: without a sort
    /// key, one draw of each tile.
    fn prepare(
        &mut self,
        cx: &mut PrepareCx<'_, '_, Self>,
        render_tiles: &[FrameTile<'_, RenderCircleLayer>],
        out: &mut Draws,
    ) {
        let layer_id = cx.base.style.base().id.as_str();
        let layer = &*cx.values.evaluated;
        let evaluated = &layer.paint;
        let pitch_with_map = *evaluated.circle_pitch_alignment.uniform() == AlignmentType::Map;
        // Over terrain, the circles stand on the frame's ground and hide
        // behind it.
        let ground = cx.frame.ground.as_deref();
        let (tiles, segments) = (&mut self.tiles, &mut self.segments);
        for tile in render_tiles {
            let tile_id = tile.id();
            let Some(render_data) = tile.data_for_pass(RENDER_PASS) else {
                continue;
            };
            let bucket = render_data.bucket;
            let Some(binders) = bucket.paint_property_binders.get(layer_id) else {
                continue;
            };
            let Some((changes, CircleTile { draw, rows, translate_in_row })) = cx.tiles.take_changes(&tile_id) else {
                continue;
            };
            let (rows, translate_in_row) = (*rows, *translate_in_row);
            let res = &mut cx.res;
            if changes.paint && rows == CircleRows::Table {
                for mesh in draw.meshes() {
                    bind_rows(
                        res,
                        mesh,
                        render_data.geometry(),
                        &binders.interleaved_vertex_buffer,
                        binders.depends_on_feature_state(),
                        FEATURE_ROWS_ID,
                        FEATURE_ROWS_SLOT,
                    );
                }
            }
            draw.stand(res, ground, tile_id.to_unwrapped(), "ground_height", &bucket.centers);
            let (draw_ubo, projection) = Self::uniforms(layer, &tile_id, binders, rows, translate_in_row, cx.frame);
            let max_radius = binders.circle_radius.statistics.max().unwrap_or_else(|| {
                evaluated.circle_radius.constant_or(&CirclePaintProperties::default_circle_radius())
            });
            let max_stroke = binders.circle_stroke_width.statistics.max().unwrap_or_else(|| {
                evaluated.circle_stroke_width.constant_or(&CirclePaintProperties::default_circle_stroke_width())
            });
            let use_grid = pitch_with_map
                && !bucket.segments.is_empty()
                && needs_globe_grid(
                    projection.projection_transition,
                    draw_ubo.globe_extrude_scale,
                    max_radius + max_stroke,
                    MAX_QUAD_SAG_PX,
                );
            let grid_template = &mut self.grid;
            let projection_variant = cx.base.projection_variant;
            let mesh = draw.mesh(use_grid, |heights_buffer| {
                let geometry = render_data.geometry();
                let vertices = bucket_vertices(geometry, &bucket.vertices)?;
                let template = grid_template.get_or_insert_with(|| PointGridTemplate::new(res));
                let mut instances = vec![per_quad(VertexBinding::of::<CircleLayoutVertex>(&vertices))];
                // The grid reads the values that vary by feature as the
                // tile's quads do.
                let (grid_rows, layout) = circle_rows(binders, &render_data.layer.paint);
                let program = if grid_rows == CircleRows::Table && reads_row_buffer(res.caps()) {
                    &programs::CIRCLE_GRID_ROW_BUFFER
                } else {
                    &programs::CIRCLE_GRID
                };
                let mut shader = res.shader_key(program, Uniforms::default(), projection_variant);
                match grid_rows {
                    CircleRows::None => {}
                    CircleRows::Table => {
                        let feature_rows = bucket_vertices(geometry, &bucket.feature_rows)?;
                        instances.push(per_quad(VertexBinding::of::<FeatureRowVertex>(&feature_rows)));
                        shader = shader.with_define(programs::CIRCLE.define(FEATURE_ROWS_DEFINE));
                    }
                    CircleRows::Inline(_) => shader = shader.with_define(programs::CIRCLE.define(ROW_INLINE_DEFINE)),
                }
                shader = shader.with_row_layout(layout);
                if let Some(heights) = heights_buffer {
                    instances.push(per_quad(height_binding(heights, "ground_height")));
                }
                let mesh = res.mesh(MeshDesc {
                    shader,
                    color_mode: ColorMode::alpha_blended(),
                    cull_face_mode: CullFaceMode::disabled(),
                    mode: DrawMode::Triangles(),
                    vertices: vec![template.vertex_binding()],
                    vertex_count: GRID_VERTICES,
                    instances: Some(instances),
                    indexes: template.indexes(),
                    // A range of each segment, of its quads' instances, as
                    // the quads' mesh has, so that the frame draws them apart.
                    ranges: bucket
                        .segments
                        .iter()
                        .map(|segment| DrawRange {
                            first_instance: (segment.vertex_offset / 4) as u32,
                            ..PointGridTemplate::range(segment.vertex_length / 4)
                        })
                        .collect(),
                    textures: Textures::default(),
                });
                if grid_rows == CircleRows::Table {
                    bind_rows(
                        res,
                        &mesh,
                        geometry,
                        &binders.interleaved_vertex_buffer,
                        binders.depends_on_feature_state(),
                        FEATURE_ROWS_ID,
                        FEATURE_ROWS_SLOT,
                    );
                }
                Some(mesh)
            });
            mesh.set_texture(res, GROUND_DEPTH_SLOT, ground.and_then(FrameGround::depth));
            let index = tiles.len();
            segments.extend(bucket.segments.iter().enumerate().map(|(segment, base)| SortedSegment {
                sort_key: base.sort_key,
                tile: index,
                segment,
            }));
            tiles.push(TileDraw { mesh: mesh.clone(), tile_id, projection, block: draw_ubo });
        }
        // A stable sort keeps segments of one key in the tiles' order, and
        // each tile's in its own, by the order its layout sorted them by.
        segments.sort_by(|a, b| compare_sort_keys(a.sort_key, b.sort_key));
        let mut rest = &segments[..];
        while let Some(first) = rest.first() {
            let run = rest
                .iter()
                .zip(first.segment..)
                .take_while(|(next, segment)| next.tile == first.tile && next.segment == *segment)
                .count();
            rest = &rest[run..];
            let Some(TileDraw { mesh, tile_id, projection, block }) = tiles.get(first.tile) else {
                continue;
            };
            let ranges = first.segment..first.segment + run;
            out.main().push_ranges_at(mesh, ranges, *tile_id, projection, Draw::DEFAULT, *block);
        }
        out.main().block(&Self::props(layer));
        tiles.clear();
        segments.clear();
    }

    // query
    fn hit(
        &self,
        values: &LayerValues<Circle>,
        region: &QueryRegion<'_>,
        feature: &dyn mln_style::feature::GeometryTileFeature,
        geometry: &mln_style::feature::GeometryCollection,
        feature_state: &mln_style::feature::FeatureState,
    ) -> Hit {
        let QueryRegion { geometry: query_geometry, screen, ground, view, projector, pixels_to_tile_units, .. } =
            *region;
        let zoom = view.zoom();
        let evaluated = &values.evaluated.paint;
        // The feature's translation, which may be its own.
        let translate = evaluated.circle_translate.evaluate_shown(&EvaluationContext::with_zoom_feature_state(
            zoom,
            Some(feature),
            Some(feature_state),
        ));
        let anchor = *evaluated.circle_translate_anchor.uniform();
        // Translate query geometry
        let translated = mln_engine::query::translate_query_geometry(
            query_geometry,
            translate,
            anchor,
            -view.bearing_rad() as f32,
            pixels_to_tile_units,
        );
        let translated_query_geometry = translated.as_ref().unwrap_or(query_geometry);

        // Evaluate functions
        let radius = evaluated.circle_radius.evaluate_shown(&EvaluationContext::with_zoom_feature_state(
            zoom,
            Some(feature),
            Some(feature_state),
        ));
        let stroke = evaluated.circle_stroke_width.evaluate_shown(&EvaluationContext::with_zoom_feature_state(
            zoom,
            Some(feature),
            Some(feature_state),
        ));
        let size = radius + stroke;

        // For pitch-alignment: map, compare feature geometry to query geometry in
        // the plane of the tile Otherwise, compare geometry in the plane of the
        // viewport A circle with fixed scaling relative to the viewport gets larger
        // in tile space as it moves into the distance A circle with fixed scaling
        // relative to the map gets smaller in viewport space as it moves into the
        // distance
        //
        // Over terrain, a circle stands at the height of the ground under its
        // center: aligned with the map, it lies in the plane at that height,
        // where the query's lines of sight meet it; aligned with the
        // viewport, it shows where it draws, which the query's screen points
        // test, wherever their lines of sight meet the ground.
        let align_with_map = *evaluated.circle_pitch_alignment.uniform() == AlignmentType::Map;
        let projected;
        let viewport_query_geometry = if align_with_map {
            translated_query_geometry
        } else {
            projected = if ground.is_some() {
                viewport_geometry(screen, view.size())
            } else {
                let tile_point =
                    |p: &mln_style::feature::GeometryCoordinate| Point::new(f64::from(p.x), f64::from(p.y));
                translated_query_geometry.iter().map(|p| project_point(region, tile_point(p), 0.0)).collect()
            };
            &projected
        };
        let transformed_size = if align_with_map { size * pixels_to_tile_units } else { size };

        // The shader hides a circle whose center the horizon covers where it
        // draws it: translated, and through the projection as blended. The
        // query finds none there either.
        // That test traces the ground, so it runs only for a point whose
        // outline meets the query.
        let drawn_translation = RenderTile::tile_unit_translation(projector.tile_id(), translate, anchor, view);
        let pitch_scale = *evaluated.circle_pitch_scale.uniform();
        let pitch_alignment = *evaluated.circle_pitch_alignment.uniform();
        for ring in geometry.iter() {
            for point in ring {
                let elevation = region.ground_height(*point);
                let drawn = Point::new(
                    f64::from(f32::from(point.x) + drawn_translation[0]),
                    f64::from(f32::from(point.y) + drawn_translation[1]),
                );
                let plane;
                let transformed_query_geometry = if align_with_map && ground.is_some() {
                    plane = region.plane_geometry(elevation, translate, anchor);
                    &plane
                } else {
                    viewport_query_geometry
                };
                let transformed_point = if align_with_map {
                    *point
                } else if ground.is_some() {
                    project_point(region, drawn, elevation)
                } else {
                    project_point(region, Point::new(f64::from(point.x), f64::from(point.y)), 0.0)
                };
                // On the globe, a circle aligned with the map draws the same
                // size everywhere, which spans more tile units away from the
                // equator.
                let size = if align_with_map {
                    transformed_size * projector.map_aligned_scale_at(&drawn) as f32
                } else {
                    transformed_size
                };
                let adjusted_size = region.pitch_scaled_size(size, *point, elevation, pitch_scale, pitch_alignment);

                if mln_engine::geo::intersection_tests::polygon_intersects_buffered_point(
                    transformed_query_geometry,
                    transformed_point,
                    adjusted_size,
                ) && region.shows(drawn, elevation)
                {
                    return Hit::InPlace;
                }
            }
        }

        Hit::Miss
    }
}
