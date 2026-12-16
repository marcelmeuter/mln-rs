use mln_engine::draw::rows::{pad_layer_rows, upload_rows};
use mln_engine::layer::binders::{CrossFadedPaintPropertyBinder, LayerBinders, PaintPropertyBinder};
use mln_engine::layer::{Bucket, GeometryVec, Upload};
use mln_style::color::Color;
use mln_style::expression::Image;
use mln_style::feature::{GeometryCollection, GeometryCoordinate};
use mln_style::hash::{HashMap, HashSet};
use mln_style::layers::fill_layer_properties::FillPaintProperties;
use mln_style::property::stage::PossiblyEvaluated;
use mln_style::subdivision_granularity::SubdivisionGranularitySetting;
use mln_style::tile_id::CanonicalTileID;
use mln_wire::sorted;

use crate::layers::fill::corners::FillArcVertex;
use crate::layers::fill::layer::draws_outline_quads;
use crate::layers::fill::mesh::{ArcBuffers, FillBuffers};
use crate::layers::segments::{Indexed, SegmentBase};
use crate::layers::tessellator::Tessellator;
use crate::log_target;

mln_engine::paint_property_binders!(
    pub struct FillBinders for FillPaintProperties<PossiblyEvaluated> {
        // The four-word values first, so that each starts a texel of the
        // rows' texture, and the pattern's pixel ratio and the opacity, two
        // words each, share one.
        fill_color: PaintPropertyBinder<Color> => ["color"],
        fill_outline_color: PaintPropertyBinder<Color> => ["outline_color"],
        fill_translate: PaintPropertyBinder<[f32; 2]> => ["translate"],
        fill_pattern: CrossFadedPaintPropertyBinder<Image> => ["pattern_from", "pattern_to", "pattern_pixel_ratio"],
        fill_opacity: PaintPropertyBinder<f32> => ["opacity"],
    }
);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub(crate) struct FillLayoutVertex {
    pub(crate) a1: [i16; 2],
}

mln_engine::vertex_attributes!(FillLayoutVertex { a1 => "pos": Short2 });

impl FillLayoutVertex {
    pub(crate) fn new(p: GeometryCoordinate) -> Self {
        FillLayoutVertex { a1: [p.x, p.y] }
    }
}

/// A [`FillLayoutVertex`] with the row of its feature in the binders' rows,
/// the vertex a bucket's draws read where a layer has a property whose value
/// varies by feature: in the vertex rather than in a buffer of its own, so
/// that the pulled outlines, which read their vertices by index from the few
/// buffers a program can read so, read it with the rest.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub(crate) struct FillRowVertex {
    pub(crate) a1: [i16; 2],
    pub(crate) feature: u32,
}

mln_engine::vertex_attributes!(FillRowVertex { a1 => "pos": Short2, feature => "feature": UInt });

#[derive(Clone, mln_wire::Wire)]
pub(crate) struct FillBucket {
    pub(crate) basic_lines: GeometryVec<u16>,
    pub(crate) basic_line_segments: Vec<SegmentBase>,

    /// The vertices the layout lays the polygons out with, which the draws
    /// read where no layer has rows.
    pub(crate) vertices: GeometryVec<FillLayoutVertex>,
    /// Where the outline segment that starts at each vertex ends, the
    /// vertex itself where none does: an instanced outline draws a segment
    /// per vertex. A device that draws the outlines as lines discards them.
    pub(crate) outline_ends: GeometryVec<FillLayoutVertex>,
    pub(crate) triangles: GeometryVec<u16>,
    pub(crate) triangle_segments: Vec<SegmentBase>,
    pub(crate) subdivision_granularity: SubdivisionGranularitySetting,
    /// Whether the layers round the polygons' corners: then `arcs` and
    /// `outline_end_arcs` say how each of `vertices` and `outline_ends`
    /// moves with the corner distance, and are empty otherwise.
    pub(crate) rounds_corners: bool,
    /// The tile units in a meter on the ground at the tile's center
    /// ([`tile_units_per_ground_meter`](crate::layers::fill_extrusion::bucket::tile_units_per_ground_meter)),
    /// the scale that the corner distance takes across the tile: 0 where the
    /// layers don't round corners.
    pub(crate) units_per_meter: f64,
    pub(crate) arcs: GeometryVec<FillArcVertex>,
    pub(crate) outline_end_arcs: GeometryVec<FillArcVertex>,
    /// `vertices` with the rows of their features in the binders' rows,
    /// which the draws read in their place where a layer has a property
    /// whose value varies by feature; empty otherwise. An outline reads a
    /// segment's row from its start's.
    pub(crate) row_vertices: GeometryVec<FillRowVertex>,
    /// The rows the layout has given features so far, where a layer has
    /// rows: one a feature with vertices.
    #[wire(skip)]
    rows: Option<usize>,

    pub(crate) paint_property_binders: LayerBinders<FillBinders>,

    #[wire(with = "sorted::map")]
    sdf_patterns: HashMap<String, bool>,
    #[wire(with = "sorted::set")]
    mixed_sdf_pattern_layers: HashSet<String>,
}

impl FillBucket {
    /// A bucket with no features of the layers of `paint_property_binders`,
    /// which splits its polygons as `subdivision_granularity` says, and
    /// rounds their corners if `rounds_corners`, in a tile with
    /// `units_per_meter` tile units in a meter on the ground.
    #[must_use]
    pub(crate) fn new(
        mut paint_property_binders: LayerBinders<FillBinders>,
        subdivision_granularity: SubdivisionGranularitySetting,
        rounds_corners: bool,
        units_per_meter: f64,
    ) -> Self {
        let has_rows = pad_layer_rows(&mut paint_property_binders);
        FillBucket {
            basic_lines: GeometryVec::default(),
            basic_line_segments: Vec::new(),
            vertices: GeometryVec::default(),
            outline_ends: GeometryVec::default(),
            triangles: GeometryVec::default(),
            triangle_segments: Vec::new(),
            subdivision_granularity,
            rounds_corners,
            units_per_meter,
            arcs: GeometryVec::default(),
            outline_end_arcs: GeometryVec::default(),
            row_vertices: GeometryVec::default(),
            rows: has_rows.then_some(0),
            paint_property_binders,
            sdf_patterns: HashMap::default(),
            mixed_sdf_pattern_layers: HashSet::default(),
        }
    }

    /// Adds the polygons of `geometry`, a feature's in the tile `canonical`.
    pub(crate) fn add_geometry(
        &mut self,
        geometry: &GeometryCollection,
        canonical: &CanonicalTileID,
        tessellator: &mut Tessellator,
    ) {
        let mut buffers = FillBuffers {
            vertices: self.vertices.get_mut(),
            outline_ends: self.outline_ends.get_mut(),
            triangles: Indexed { indexes: self.triangles.get_mut(), segments: &mut self.triangle_segments },
            lines: Indexed { indexes: self.basic_lines.get_mut(), segments: &mut self.basic_line_segments },
            arcs: self
                .rounds_corners
                .then(|| ArcBuffers { vertices: self.arcs.get_mut(), outline_ends: self.outline_end_arcs.get_mut() }),
        };
        let granularity = self.subdivision_granularity.fill.granularity_for_zoom_level(canonical.z);
        buffers.add_polygons(geometry, canonical, granularity, tessellator);
    }

    /// Gives the vertices from `first` on, those of the feature added last,
    /// the feature's row, where the layers have rows and the feature
    /// vertices: the number of rows then, up to which the binders take its
    /// values.
    pub(crate) fn add_feature_row(&mut self, first: usize) -> Option<usize> {
        let rows = self.rows.as_mut()?;
        let vertices = self.vertices.len();
        if vertices <= first {
            return None;
        }
        let feature = *rows as u32;
        *rows += 1;
        let row_vertices = self.row_vertices.get_mut();
        let added = &self.vertices.get_mut()[row_vertices.len()..];
        row_vertices.extend(added.iter().map(|vertex| FillRowVertex { a1: vertex.a1, feature }));
        Some(*rows)
    }

    /// Whether the bucket has anything to draw.
    #[must_use]
    pub(crate) fn has_data(&self) -> bool {
        !self.triangle_segments.is_empty() || !self.basic_line_segments.is_empty()
    }

    /// Records whether the layer `layer_id` draws a pattern that is an SDF
    /// image; a layer can't mix both.
    pub(crate) fn record_sdf_pattern(&mut self, layer_id: &str, sdf: bool) {
        match self.sdf_patterns.get(layer_id) {
            None => {
                self.sdf_patterns.insert(layer_id.to_owned(), sdf);
            }
            Some(&existing) => {
                if existing != sdf && self.mixed_sdf_pattern_layers.insert(layer_id.to_owned()) {
                    tracing::warn!(
                        target: log_target::STYLE,
                        layer_id = %layer_id,
                        "Cannot mix SDF and non-SDF fill patterns in a layer"
                    );
                }
            }
        }
    }

    /// Whether the layer `layer_id`'s patterns are SDF images.
    #[must_use]
    pub(crate) fn is_sdf_pattern(&self, layer_id: &str) -> bool {
        self.sdf_patterns.get(layer_id).copied().unwrap_or(false)
    }
}

impl Bucket for FillBucket {
    fn upload(&mut self, up: &mut Upload<'_>) {
        if self.row_vertices.is_empty() {
            up.vec(&mut self.vertices);
        } else {
            up.vec(&mut self.row_vertices);
            self.vertices.discard();
        }
        up.indexes(&mut self.triangles);
        if self.rounds_corners {
            up.vec(&mut self.arcs);
        }
        if let Some(caps) = up.caps() {
            if draws_outline_quads(caps) {
                self.basic_lines.discard();
                up.vec(&mut self.outline_ends);
                if self.rounds_corners {
                    up.vec(&mut self.outline_end_arcs);
                }
            } else {
                up.indexes(&mut self.basic_lines);
                self.outline_ends.discard();
                self.outline_end_arcs.discard();
            }
        }
        upload_rows(up, &mut self.paint_property_binders);
    }
}

#[cfg(test)]
#[path = "bucket_test.rs"]
mod tests;
