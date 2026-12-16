use mln_engine::layer::binders::PaintBinders as _;
// The tiles are drawn (additively, kernel density) into a half-float
// target of the layer's own; the layer's draw on the frame colors that
// texture through the color ramp.

use std::rc::Rc;

use glam::dcamera::rh::proj::opengl::orthographic;
use mln_engine::draw::ground::height_binding;
use mln_engine::draw::projection::{TileTransform, globe_extrude_scale, tile_projection_ubo};
use mln_engine::draw::rows::{
    FEATURE_ROWS_DEFINE, FeatureRowVertex, NOT_IN_ROW, RowLayout, bind_rows, reads_row_buffer, row_offset, row_quads,
};
use mln_engine::draw::{
    Depth, Draw, Draws, Group, IndexBuffer, LayerFrame, Mesh, MeshDesc, Pass, Target, Texture, Textures, Uniforms,
    VertexBinding, VertexBuffer,
};
use mln_engine::layer::{
    EvaluateCx, Evaluation, Features, FrameTile, Layer, LayerValues, OnTerrain, PrepareCx, ShadersCx, TileCx, TileData,
    bucket_indexes, bucket_vertices,
};
use mln_engine::tile::OverscaledTileID;
use mln_gfx::projection_variant::ProjectionVariant;
use mln_gfx::shaders::bindings::{TextureSlot, VerticesBinding};
use mln_gfx::shaders::layer_ubo::ProjectionUBO;
use mln_gfx::texture2d::SamplerState;
use mln_gfx::types::{TextureChannelDataType, TextureFilterType, TextureWrapType};
use mln_gfx::{ColorMode, CullFaceMode, DrawMode, Rgba};
use mln_style::StyleValue as _;
use mln_style::bitmap::PremultipliedImage;
use mln_style::layers::Heatmap;
use mln_style::layers::heatmap_layer_properties::{HeatmapPaintProperties, default_heatmap_color};
use mln_style::property::stage::PossiblyEvaluated;
use mln_style::size::Size;

use crate::layers::color_ramp::{BLENDED_RAMP_WIDTH, ColorRampState, color_ramp_image};
use crate::layers::heatmap::bucket::{HeatmapBinders, HeatmapLayoutVertex};
use crate::layers::heatmap::layout::HeatmapLayout;
use crate::layers::heatmap::programs;
use crate::layers::heatmap::ubo::{HeatmapDrawableUBO, HeatmapEvaluatedPropsUBO, HeatmapTexturePropsUBO};
use crate::layers::point_grid::{
    GRID_VERTICES, MAX_QUAD_SAG_PX, PointDraw, PointGridTemplate, needs_globe_grid, per_quad,
};
use crate::layers::quads::{QUAD_RANGE, quad_triangle_indices};
use crate::layers::segments::SegmentBase;

/// The slots of the programs' textures that the draws bind.
const COLOR_RAMP_SLOT: TextureSlot = programs::HEATMAP_TEXTURE.texture_slot("color_ramp");
const IMAGE_SLOT: TextureSlot = programs::HEATMAP_TEXTURE.texture_slot("image");
const FEATURE_ROWS_SLOT: TextureSlot = programs::HEATMAP.texture_slot("feature_rows");
const _: () = assert!(programs::HEATMAP_GRID.texture_slot("feature_rows").index() == FEATURE_ROWS_SLOT.index());

/// The id of the storage buffer of the rows, which the quads' and the
/// grids' programs share.
const FEATURE_ROWS_ID: VerticesBinding = programs::HEATMAP_ROW_BUFFER.vertices_binding("featureRows");
const _: () =
    assert!(programs::HEATMAP_GRID_ROW_BUFFER.vertices_binding("featureRows").index() == FEATURE_ROWS_ID.index());

/// The pass the layer's draws draw in, onto the frame and into its render
/// target.
const RENDER_PASS: Pass = Pass::Translucent;

/// The variant define of a key whose draw reads the values that vary by
/// feature from its own row, in its block, rather than from each feature's.
const ROW_INLINE_DEFINE: &str = "ROW_INLINE";

/// A tile's draws of its kernels, and where it reads the values that vary by
/// feature.
pub(crate) struct HeatmapTile {
    draw: PointDraw,
    rows: HeatmapRows,
}

/// Where a heatmap draw reads the paint values that vary by feature.
#[derive(Clone, Copy, PartialEq)]
enum HeatmapRows {
    /// None vary: it reads the layer's.
    None,
    /// From each feature's row of the bucket's rows.
    Table,
    /// From one row of its own, in its block, where every feature of the
    /// tile has the same values: the row's one quad.
    Inline([f32; 4]),
}

/// Where a draw over `binders` reads the values of `evaluated` that vary by
/// feature now, and the defines that bake its row layout into its pipeline:
/// `ROW_<NAME>`, where each such property's values are, as the shaders'
/// `row_constants` name them, and of a table, `ROW_QUADS`, the quads of a
/// row. A property without one takes the layer's value.
///
/// Where every one of them has the same values for every feature of the
/// tile, the draw holds them itself, laid out anew in one quad.
fn heatmap_rows(
    binders: &HeatmapBinders,
    evaluated: &HeatmapPaintProperties<PossiblyEvaluated>,
) -> (HeatmapRows, RowLayout) {
    let rows = &binders.interleaved_vertex_buffer;
    if rows.stride == 0 {
        return (HeatmapRows::None, Vec::new());
    }
    // Each property's name, where its values are in the bucket's rows, and
    // the values every feature of the tile has, if they all have the same.
    let table = [
        (
            "WEIGHT",
            row_offset(&binders.heatmap_weight, rows, evaluated.heatmap_weight.is_constant()),
            binders.heatmap_weight.tile_value(),
        ),
        (
            "RADIUS",
            row_offset(&binders.heatmap_radius, rows, evaluated.heatmap_radius.is_constant()),
            binders.heatmap_radius.tile_value(),
        ),
    ];
    let varying: Vec<_> = table.into_iter().filter(|&(_, offset, _)| offset != NOT_IN_ROW).collect();
    if varying.is_empty() {
        return (HeatmapRows::None, Vec::new());
    }
    if let Some((row, layout)) = inline_row(&varying) {
        return (HeatmapRows::Inline(row), layout);
    }
    let quads = std::iter::once(("QUADS", row_quads(rows)));
    let layout = varying.iter().map(|(name, offset, _)| (*name, *offset));
    (HeatmapRows::Table, quads.chain(layout).collect())
}

/// The draw's own row of the properties `varying`, each a name, its offset
/// in the bucket's rows and its tile value, and the row's layout, where
/// each has a tile value.
fn inline_row(varying: &[(&'static str, u32, Option<[f32; 4]>)]) -> Option<([f32; 4], RowLayout)> {
    let mut row = [0.0f32; 4];
    let mut layout = Vec::new();
    for (index, &(name, _, value)) in varying.iter().enumerate() {
        let at = index * 2;
        row.get_mut(at..at + 2)?.copy_from_slice(&value?[..2]);
        layout.push((name, at as u32));
    }
    Some((row, layout))
}

pub(crate) struct RenderHeatmapLayer {
    color_ramp: Rc<PremultipliedImage>,
    color_ramp_state: ColorRampState,

    /// The target the tiles draw their heat into, which the layer's draw
    /// colors onto the frame.
    target: Option<Target>,

    shared_texture_vertices: Option<VertexBuffer>,
    /// The mesh of the layer's draw of the frame, built on its first frame.
    texture: Option<Mesh>,
    /// The texture of the color ramp image that `texture` samples, made
    /// again for a new image.
    color_ramp_texture: Option<(Rc<PremultipliedImage>, Texture)>,
    /// Shared 3 by 3 grid template instanced for large kernels on the globe,
    /// created on first use.
    grid: Option<PointGridTemplate>,
}

impl RenderHeatmapLayer {
    fn update_color_ramp(&mut self, values: &LayerValues<Heatmap>) {
        let mut color_value = values.transitioning.heatmap_color.value().clone();
        if color_value.is_undefined() {
            color_value = default_heatmap_color();
        }

        // The texture shares the ramp image, so a new one replaces it.
        if let Some(image) = color_ramp_image(
            &color_value,
            BLENDED_RAMP_WIDTH,
            self.color_ramp_state.global_state(),
            self.color_ramp_state.camera(),
        ) {
            self.color_ramp = Rc::new(image);
        }
    }
}

impl Layer for RenderHeatmapLayer {
    type Style = Heatmap;
    type Input = Features<HeatmapLayout>;
    type Tile = HeatmapTile;

    const TERRAIN: OnTerrain = OnTerrain::Stands { hides_behind_ground: false };

    fn new(_values: &LayerValues<Heatmap>) -> Self {
        RenderHeatmapLayer {
            color_ramp: Rc::new(PremultipliedImage::new(Size::new(256, 1))),
            color_ramp_state: ColorRampState::default(),
            target: None,
            shared_texture_vertices: None,
            texture: None,
            color_ramp_texture: None,
            grid: None,
        }
    }

    fn evaluate(&mut self, cx: EvaluateCx<'_, Self>) -> Evaluation {
        // Build the ramp here rather than in transition(), which has no global state.
        if self.color_ramp_state.update(cx.values.transitioning.heatmap_color.value(), cx.parameters) {
            self.update_color_ramp(cx.values);
        }
        let evaluated = &*cx.evaluated;
        if *evaluated.paint.heatmap_opacity.uniform() > 0.0 { Evaluation::TRANSLUCENT } else { Evaluation::NONE }
    }

    /// The kernels' shader, of the variant that reads the constant paint
    /// values from uniforms, and the shader that colors their heat.
    fn shaders(&self, cx: &mut ShadersCx<'_, '_, Self>) {
        let uniforms = HeatmapBinders::uniforms(&cx.values.evaluated.paint);
        let kernels = cx.res.shader_key(&programs::HEATMAP, uniforms, cx.projection);
        cx.add(kernels);
        let texture = cx.res.shader_key(&programs::HEATMAP_TEXTURE, Uniforms::default(), ProjectionVariant::Mercator);
        cx.add(texture);
    }

    /// The draw of a tile's kernels into the layer's target.
    fn tile(
        &mut self,
        cx: &mut TileCx<'_, '_, Self>,
        tile: FrameTile<'_, RenderHeatmapLayer>,
        _data: TileData<'_, RenderHeatmapLayer>,
        _previous: Option<HeatmapTile>,
    ) -> Option<HeatmapTile> {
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
        let (rows, layout) = heatmap_rows(binders, &render_data.layer.paint);
        let mut vertex_bindings = vec![VertexBinding::of::<HeatmapLayoutVertex>(&vertices)];
        let program = if rows == HeatmapRows::Table && reads_row_buffer(res.caps()) {
            &programs::HEATMAP_ROW_BUFFER
        } else {
            &programs::HEATMAP
        };
        let mut shader = res.shader_key(program, Uniforms::default(), cx.base.projection_variant);
        match rows {
            HeatmapRows::None => {}
            HeatmapRows::Table => {
                let feature_rows = bucket_vertices(geometry, &bucket.feature_rows)?;
                vertex_bindings.push(VertexBinding::of::<FeatureRowVertex>(&feature_rows));
                shader = shader.with_define(programs::HEATMAP.define(FEATURE_ROWS_DEFINE));
            }
            HeatmapRows::Inline(_) => shader = shader.with_define(programs::HEATMAP.define(ROW_INLINE_DEFINE)),
        }
        shader = shader.with_row_layout(layout);
        let mesh = res.mesh(MeshDesc {
            shader,
            color_mode: ColorMode::additive(),
            cull_face_mode: CullFaceMode::disabled(),
            mode: DrawMode::Triangles(),
            vertices: vertex_bindings,
            vertex_count: if bucket.segments.is_empty() { 0 } else { bucket.vertices.len() },
            instances: None,
            indexes,
            ranges: bucket.segments.iter().map(SegmentBase::range).collect(),
            textures: Textures::default(),
        });
        if rows == HeatmapRows::Table {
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
        Some(HeatmapTile { draw: PointDraw::new(mesh), rows })
    }

    /// Pushes the tiles' draws into the layer's target, of half the
    /// view's size and at least a texel each way, and the layer's draw of
    /// the frame, which colors the target's heat onto it.
    fn prepare(
        &mut self,
        cx: &mut PrepareCx<'_, '_, Self>,
        render_tiles: &[FrameTile<'_, RenderHeatmapLayer>],
        out: &mut Draws,
    ) {
        let viewport_size = cx.frame.view.size();
        let size = mln_gfx::Size::new((viewport_size.width / 2).max(1), (viewport_size.height / 2).max(1));
        // The tiles' draws add their heat to none.
        let target = self
            .target
            .get_or_insert_with(|| cx.res.target(size, TextureChannelDataType::HalfFloat, Rgba::TRANSPARENT));
        target.set_size(&mut cx.res, size);
        Self::draw_tiles(&mut self.grid, cx, render_tiles, out.target(target));
        self.draw_texture(cx, out);
    }
}

impl RenderHeatmapLayer {
    /// Pushes the tiles' draws into `target`, the group of the layer's
    /// target, with their meshes in the tiles' values.
    fn draw_tiles(
        grid_template: &mut Option<PointGridTemplate>,
        cx: &mut PrepareCx<'_, '_, Self>,
        render_tiles: &[FrameTile<'_, RenderHeatmapLayer>],
        target: &mut Group,
    ) {
        /// Effective zero and Gaussian coefficient matching the heatmap vertex
        /// shader, used to bound the extruded kernel quad radius.
        const ZERO: f32 = 1.0 / 255.0 / 16.0;
        const GAUSS_COEF: f32 = 0.398_942_3;

        let PrepareCx { base, values, tiles, res, frame, .. } = cx;

        let evaluated = &values.evaluated.paint;
        let intensity = *evaluated.heatmap_intensity.uniform();
        for tile in render_tiles {
            let tile_id = tile.id();

            let Some(render_data) = tile.data_for_pass(RENDER_PASS) else {
                continue;
            };
            let bucket = render_data.bucket;
            let Some(binders) = bucket.paint_property_binders.get(&base.style.base().id) else {
                continue;
            };
            let Some((changes, HeatmapTile { draw, rows })) = tiles.take_changes(&tile_id) else {
                continue;
            };
            let rows = *rows;
            if changes.paint && rows == HeatmapRows::Table {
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
            // Over terrain, the kernels stand on the frame's ground. They
            // don't hide behind it: their density adds up on the screen.
            let ground = frame.ground.as_deref();
            let centers = &bucket.centers;
            draw.stand(res, ground, tile_id.to_unwrapped(), "ground_height", centers);
            let (drawable, projection) = Self::tile_uniforms(&tile_id, binders, rows, frame);
            let max_radius = binders.heatmap_radius.statistics.max().unwrap_or_else(|| {
                evaluated.heatmap_radius.constant_or(&HeatmapPaintProperties::default_heatmap_radius())
            });
            let max_weight = binders.heatmap_weight.statistics.max().unwrap_or_else(|| {
                evaluated.heatmap_weight.constant_or(&HeatmapPaintProperties::default_heatmap_weight())
            });
            let scale =
                (-2.0 * (ZERO / (max_weight.max(ZERO) * intensity.max(ZERO) * GAUSS_COEF)).ln()).max(0.0).sqrt() / 3.0;
            // The heatmap target is half the viewport's resolution per axis, so
            // 2 * MAX_QUAD_SAG_PX screen pixels of outer-quad sag is MAX_QUAD_SAG_PX
            // heatmap texels.
            let use_grid = !bucket.segments.is_empty()
                && needs_globe_grid(
                    projection.projection_transition,
                    drawable.globe_extrude_scale,
                    max_radius * scale,
                    2.0 * MAX_QUAD_SAG_PX,
                );
            let projection_variant = base.projection_variant;
            let mesh = draw.mesh(use_grid, |heights_buffer| {
                let geometry = render_data.geometry();
                let vertices = bucket_vertices(geometry, &bucket.vertices)?;
                let template = grid_template.get_or_insert_with(|| PointGridTemplate::new(res));
                let mut instances = vec![per_quad(VertexBinding::of::<HeatmapLayoutVertex>(&vertices))];
                // The grid reads the values that vary by feature as the
                // tile's quads do.
                let (grid_rows, layout) = heatmap_rows(binders, &render_data.layer.paint);
                let program = if grid_rows == HeatmapRows::Table && reads_row_buffer(res.caps()) {
                    &programs::HEATMAP_GRID_ROW_BUFFER
                } else {
                    &programs::HEATMAP_GRID
                };
                let mut shader = res.shader_key(program, Uniforms::default(), projection_variant);
                match grid_rows {
                    HeatmapRows::None => {}
                    HeatmapRows::Table => {
                        let feature_rows = bucket_vertices(geometry, &bucket.feature_rows)?;
                        instances.push(per_quad(VertexBinding::of::<FeatureRowVertex>(&feature_rows)));
                        shader = shader.with_define(programs::HEATMAP.define(FEATURE_ROWS_DEFINE));
                    }
                    HeatmapRows::Inline(_) => shader = shader.with_define(programs::HEATMAP.define(ROW_INLINE_DEFINE)),
                }
                shader = shader.with_row_layout(layout);
                if let Some(heights) = heights_buffer {
                    instances.push(per_quad(height_binding(heights, "ground_height")));
                }
                let mesh = res.mesh(MeshDesc {
                    shader,
                    color_mode: ColorMode::additive(),
                    cull_face_mode: CullFaceMode::disabled(),
                    mode: DrawMode::Triangles(),
                    vertices: vec![template.vertex_binding()],
                    vertex_count: GRID_VERTICES,
                    instances: Some(instances),
                    indexes: template.indexes(),
                    ranges: vec![PointGridTemplate::range(bucket.vertices.len() / 4)],
                    textures: Textures::default(),
                });
                if grid_rows == HeatmapRows::Table {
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
            // The draws keep the order they're pushed in, the tiles'.
            let target_draw = Draw { depth: Depth::Off, ..Draw::DEFAULT };
            target.push_at(mesh, tile_id, &projection, target_draw, drawable);
        }

        target.block(&Self::tile_props(evaluated));
    }

    /// The block and the projection of the draw of `tile_id`, whose bucket's
    /// binders are `binders` and which reads the values that vary by feature
    /// as `rows` says.
    fn tile_uniforms(
        tile_id: &OverscaledTileID,
        binders: &HeatmapBinders,
        rows: HeatmapRows,
        frame: &LayerFrame<'_>,
    ) -> (HeatmapDrawableUBO, ProjectionUBO) {
        let zoom = frame.view.zoom() as f32;
        let tile_id = tile_id.to_unwrapped();
        let projection = tile_projection_ubo(&tile_id, frame, TileTransform::NONE);
        let drawable = HeatmapDrawableUBO {
            matrix: projection.fallback_matrix,
            extrude_scale: tile_id.pixels_to_tile_units(1.0, zoom),
            weight_t: binders.heatmap_weight.interpolation_factor(zoom),
            radius_t: binders.heatmap_radius.interpolation_factor(zoom),
            globe_extrude_scale: globe_extrude_scale(frame.view, &tile_id),
            inline_row: match rows {
                HeatmapRows::Inline(row) => row,
                HeatmapRows::None | HeatmapRows::Table => [0.0; 4],
            },
        };
        (drawable, projection)
    }

    /// The block that the tiles' draws into the target share, of a
    /// layer of the paint values `evaluated`.
    fn tile_props(evaluated: &HeatmapPaintProperties<PossiblyEvaluated>) -> HeatmapEvaluatedPropsUBO {
        HeatmapEvaluatedPropsUBO {
            weight: evaluated.heatmap_weight.uniform_or(&HeatmapPaintProperties::default_heatmap_weight()),
            radius: evaluated.heatmap_radius.uniform_or(&HeatmapPaintProperties::default_heatmap_radius()),
            intensity: *evaluated.heatmap_intensity.uniform(),
            padding: 0.0,
        }
    }

    /// Pushes into `out`'s main group the layer's draw of the frame, which
    /// colors the heat of the layer's target onto it through the layer's
    /// color ramp, with a mesh it builds once.
    fn draw_texture(&mut self, cx: &mut PrepareCx<'_, '_, Self>, out: &mut Draws) {
        let RenderHeatmapLayer { color_ramp, target, shared_texture_vertices, texture, color_ramp_texture, .. } = self;
        let Some(target) = target.as_ref() else {
            return;
        };
        let res = &mut cx.res;
        let heatmap_texture_shader =
            res.shader_key(&programs::HEATMAP_TEXTURE, Uniforms::default(), ProjectionVariant::Mercator);
        if !color_ramp_texture.as_ref().is_some_and(|(image, _)| Rc::ptr_eq(image, color_ramp)) {
            let sampler = SamplerState {
                filter: TextureFilterType::Linear,
                wrap_u: TextureWrapType::Clamp,
                wrap_v: TextureWrapType::Clamp,
                ..Default::default()
            };
            let texture = res.image_texture(Rc::clone(color_ramp), sampler);
            *color_ramp_texture = Some((Rc::clone(color_ramp), texture));
        }
        let color_ramp = color_ramp_texture.as_ref().map(|(_, texture)| texture);
        if let Some(draw) = texture {
            draw.set_texture(res, COLOR_RAMP_SLOT, color_ramp);
        } else {
            let vertices = shared_texture_vertices
                .get_or_insert_with(|| res.vertices(&crate::layers::heatmap::heatmap_texture_vertices()))
                .clone();
            let mut textures = Textures::default();
            textures[IMAGE_SLOT] = Some(target.texture().clone());
            textures[COLOR_RAMP_SLOT] = color_ramp.cloned();
            let indexes: IndexBuffer = res.indexes(&quad_triangle_indices());
            let mesh = res.mesh(MeshDesc {
                shader: heatmap_texture_shader,
                color_mode: ColorMode::alpha_blended(),
                cull_face_mode: CullFaceMode::disabled(),
                mode: DrawMode::Triangles(),
                vertices: vec![VertexBinding::of::<HeatmapLayoutVertex>(&vertices)],
                vertex_count: 4,
                instances: None,
                indexes,
                ranges: vec![QUAD_RANGE],
                textures,
            });
            *texture = Some(mesh);
        }
        let Some(draw) = texture.as_ref() else {
            return;
        };
        let size = cx.destination_size();
        let m = orthographic(0.0, f64::from(size.width), f64::from(size.height), 0.0, -1.0, 1.0);
        let props = HeatmapTexturePropsUBO {
            matrix: m.as_mat4().to_cols_array(),
            opacity: *cx.values.evaluated.paint.heatmap_opacity.uniform(),
            pad1: 0.0,
            pad2: 0.0,
            pad3: 0.0,
        };
        out.main().push(draw, Draw::DEFAULT, ()).block(&props);
    }
}
