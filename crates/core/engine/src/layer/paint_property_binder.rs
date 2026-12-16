// The binders of a layer's data-driven paint properties, which write each
// feature's values into the vertices its draws read: `PaintPropertyBinder<T>`
// for a constant, source or composite function, and
// `CrossFadedPaintPropertyBinder<T>` for the cross-faded (pattern) ones.
// `paint_property_binders!` declares a layer type's set of them.
//
// The binders write into the bucket's `InterleavedVertexBuffer`, which is
// passed in, in the vertices' in-memory layout (native-endian floats and
// u16s), so the buffer is the GPU vertex data as it uploads.

use mln_gfx::gfx_types::AttributeDataType;
use mln_style::color::Color;
use mln_style::crs::WorldMapping;
use mln_style::expression::{Dependency, EvaluationContext, Image, Value, ValueConverter};
use mln_style::feature::GeometryTileFeature;
use mln_style::hash::HashMap;
use mln_style::property::evaluated::{Evaluated, Faded};
use mln_style::property::expression::PropertyExpression;
use mln_style::range::Range;
use mln_style::tile_id::CanonicalTileID;
use mln_style::types::Rotation;

use crate::draw::vertex::{VertexAttribute, VertexBinding};
use crate::draw::vertex_attribute::Uniforms;
use crate::draw::vertices::VertexBuffer;
use crate::layer::bucket_geometry::GeometryVec;
use crate::layer::paint_property_statistics::{PaintPropertyStatistics, StatisticValue};
use crate::text::atlas::ImagePositions;
use crate::tile::TileLayer;
use crate::tile::feature::feature_id_to_string;

/// Maps vertex range to feature index.
#[derive(Clone, Copy, Debug, PartialEq, Eq, mln_wire::Wire)]
pub(crate) struct FeatureVertexRange {
    pub(crate) feature_index: usize,
    pub(crate) start: usize,
    pub(crate) end: usize,
}

/// The vertex ranges of each feature, by id, of a binder whose values depend
/// on feature state. A layout adds features in tile order, not id order. It
/// is written in id order (`mln_wire::sorted`), so that a bucket always
/// encodes to the same bytes.
#[derive(Clone, Debug, mln_wire::Wire)]
pub(crate) struct FeatureVertexRanges {
    canonical: CanonicalTileID,
    world: WorldMapping,
    #[wire(with = "mln_wire::sorted::map")]
    ranges: HashMap<String, Vec<FeatureVertexRange>>,
}

impl FeatureVertexRanges {
    /// Keep the coordinate system with the vertices that need reevaluation.
    /// A binder that never reads feature state needs neither.
    fn record(map: &mut Option<Box<Self>>, cx: &PopulateContext<'_>, start: usize) {
        let Some(id) = feature_id_to_string(&cx.feature.id()) else { return };
        let map = map.get_or_insert_with(|| {
            Box::new(Self { canonical: *cx.canonical, world: cx.world.clone(), ranges: HashMap::default() })
        });
        map.ranges.entry(id).or_default().push(FeatureVertexRange { feature_index: cx.index, start, end: cx.length });
    }
}

/// The data-driven attribute values of all the binders of one
/// `paint_property_binders!` struct, one interleaved vertex per layout
/// vertex.
#[derive(Clone, Debug, Default, PartialEq, mln_wire::Wire)]
pub struct InterleavedVertexBuffer {
    pub stride: usize,
    pub vertex_count: usize,
    pub shared_vertex_vector: GeometryVec<u8>,
}

impl InterleavedVertexBuffer {
    /// Writes `value` at `offset` in each of the vertices `indexes`.
    pub fn fill(&mut self, indexes: std::ops::Range<usize>, offset: usize, value: &[u8]) {
        // Taking the vertices copies a worker's buffer into wasm memory.
        if indexes.is_empty() {
            return;
        }
        let stride = self.stride;
        let data = self.shared_vertex_vector.get_mut();
        for index in indexes {
            let start = stride * index + offset;
            debug_assert!(start + value.len() <= data.len());
            data[start..start + value.len()].copy_from_slice(value);
        }
    }

    /// Appends a field of `size` bytes, aligned to `alignment`, to the vertex
    /// format and returns its offset.
    pub fn extend_vertex_format(&mut self, size: usize, alignment: usize) -> usize {
        let mut offset = self.stride & (alignment - 1);
        if offset != 0 {
            offset = alignment - offset;
        }

        let vertex_offset = self.stride + offset;
        self.stride += size + offset;

        vertex_offset
    }
}

/// The value types of data-driven paint properties with a single attribute
/// (`float` and `Color` in circle, fill and line): the attribute's value of
/// a value ([`attribute_value`](Self::attribute_value)), and its type.
pub trait BinderValue: Clone + Default + ValueConverter + StatisticValue + std::fmt::Debug + 'static {
    /// The number of floats `attribute_value` uses.
    const DIMENSIONS: usize;
    /// The attribute's type for a value that doesn't change with the zoom.
    const BASE_DATA_TYPE: AttributeDataType;
    /// The attribute's type for a value interpolated between two zooms.
    const INTERPOLATED_DATA_TYPE: AttributeDataType;

    /// The attribute's floats; only the first `DIMENSIONS` entries are used.
    fn attribute_value(&self) -> [f32; 2];

    /// The attribute values of a property that the shader interpolates between
    /// `min` and `max`, its values at the zoom stops: `min`'s, then `max`'s, in
    /// the first `2 * DIMENSIONS` floats.
    fn zoom_stop_values(min: &Self, max: &Self) -> [f32; 4] {
        let mut values = [0.0; 4];
        values[..Self::DIMENSIONS].copy_from_slice(&min.attribute_value()[..Self::DIMENSIONS]);
        values[Self::DIMENSIONS..2 * Self::DIMENSIONS].copy_from_slice(&max.attribute_value()[..Self::DIMENSIONS]);
        values
    }

    /// The words of both zooms' values `t` of the way from `from`'s to
    /// `to`'s, as `zoom_stop_values` writes them: each float mixed.
    #[must_use]
    fn mix_words(from: [f32; 4], to: [f32; 4], t: f32) -> [f32; 4] {
        std::array::from_fn(|i| from[i] + (to[i] - from[i]) * t)
    }
}

impl BinderValue for f32 {
    const DIMENSIONS: usize = 1;
    const BASE_DATA_TYPE: AttributeDataType = AttributeDataType::Float;
    const INTERPOLATED_DATA_TYPE: AttributeDataType = AttributeDataType::Float2;

    fn attribute_value(&self) -> [f32; 2] {
        [*self, 0.0]
    }
}

/// Packs two values into a `u16`: `a as u16 * 256 + b as u16`, computed as an
/// `i32` and truncated.
fn pack_uint8_pair(a: f32, b: f32) -> u16 {
    (i32::from(a as u16) * 256 + i32::from(b as u16)) as u16
}

impl BinderValue for Color {
    const DIMENSIONS: usize = 2;
    const BASE_DATA_TYPE: AttributeDataType = AttributeDataType::Float2;
    const INTERPOLATED_DATA_TYPE: AttributeDataType = AttributeDataType::Float4;

    /// Encode a four-component color value into a pair of floats, with 8
    /// bits for each component: for each float we use the upper 8 bits for
    /// one component (e.g. (color.r * 255) * 256), and the lower 8 for
    /// another.
    ///
    /// Also note that colors come in as floats 0..1, so we scale by 255.
    ///
    /// The values of no color ([`Color::NONE`]) are negative, as no color's
    /// are, for a layer whose shader colors a feature without one another
    /// way.
    fn attribute_value(&self) -> [f32; 2] {
        if *self == Color::NONE {
            return [-1.0; 2];
        }
        let [r, g, b, a] = self.to_premultiplied();
        [f32::from(pack_uint8_pair(255.0 * r, 255.0 * g)), f32::from(pack_uint8_pair(255.0 * b, 255.0 * a))]
    }

    /// Mixes each zoom's color as [`Color::interpolate`] does: its
    /// components apart, not premultiplied.
    fn mix_words(from: [f32; 4], to: [f32; 4], t: f32) -> [f32; 4] {
        // The premultiplied components of a color's two floats, 0 to 255.
        let unpack = |packed: [f32; 2]| {
            let pair = |packed: f32| {
                let high = (packed / 256.0).floor();
                [high, packed - high * 256.0]
            };
            let ([r, g], [b, a]) = (pair(packed[0]), pair(packed[1]));
            let straight = |c: f32| if a > 0.0 { c * 255.0 / a } else { 0.0 };
            [straight(r), straight(g), straight(b), a]
        };
        let mix = |from: [f32; 2], to: [f32; 2]| {
            let (mut from, mut to) = (unpack(from), unpack(to));
            // A transparent color keeps no components but its alpha, so it
            // fades with the other's, as a transparent version of it.
            if from[3] == 0.0 {
                from = [to[0], to[1], to[2], 0.0];
            } else if to[3] == 0.0 {
                to = [from[0], from[1], from[2], 0.0];
            }
            let [r, g, b, a] = std::array::from_fn::<f32, 4, _>(|i| from[i] + (to[i] - from[i]) * t);
            let premultiplied = |c: f32| (c * a / 255.0).round();
            [
                f32::from(pack_uint8_pair(premultiplied(r), premultiplied(g))),
                f32::from(pack_uint8_pair(premultiplied(b), a.round())),
            ]
        };
        let [r0, g0] = mix([from[0], from[1]], [to[0], to[1]]);
        let [r1, g1] = mix([from[2], from[3]], [to[2], to[3]]);
        [r0, g0, r1, g1]
    }
}

impl BinderValue for [f32; 2] {
    const DIMENSIONS: usize = 2;
    const BASE_DATA_TYPE: AttributeDataType = AttributeDataType::Float2;
    const INTERPOLATED_DATA_TYPE: AttributeDataType = AttributeDataType::Float4;

    fn attribute_value(&self) -> [f32; 2] {
        *self
    }
}

impl BinderValue for Rotation {
    const DIMENSIONS: usize = 1;
    const BASE_DATA_TYPE: AttributeDataType = AttributeDataType::Float;
    const INTERPOLATED_DATA_TYPE: AttributeDataType = AttributeDataType::Float2;

    fn attribute_value(&self) -> [f32; 2] {
        [self.angle() as f32, 0.0]
    }

    fn zoom_stop_values(min: &Self, max: &Self) -> [f32; 4] {
        let a = min.angle() as f32;
        let mut b = max.angle() as f32;
        let diff = b - a;
        if diff > 180.0 {
            b -= 360.0;
        } else if diff < -180.0 {
            b += 360.0;
        }
        [a, b, 0.0, 0.0]
    }
}

impl BinderValue for bool {
    const DIMENSIONS: usize = 1;
    const BASE_DATA_TYPE: AttributeDataType = AttributeDataType::Float;
    const INTERPOLATED_DATA_TYPE: AttributeDataType = AttributeDataType::Float2;

    fn attribute_value(&self) -> [f32; 2] {
        [if *self { 1.0 } else { 0.0 }, 0.0]
    }
}

/// The attribute values of a property that the shader interpolates between
/// `min` and `max`, its values at the zoom stops: `min`'s, then `max`'s, in
/// the first `2 * T::DIMENSIONS` floats.
fn zoom_stop_values<T: BinderValue>(min: &T, max: &T) -> [f32; 4] {
    T::zoom_stop_values(min, max)
}

/// The data of a `PaintPropertyBinder` subclass.
#[derive(Clone, Debug, mln_wire::Wire)]
pub(crate) enum PaintPropertyBinderKind<T> {
    Constant {
        constant: T,
    },
    SourceFunction {
        expression: PropertyExpression<T>,
        default_value: T,
        feature_map: Option<Box<FeatureVertexRanges>>,
        vertex_data: InterleavedVertexData,
    },
    CompositeFunction {
        expression: PropertyExpression<T>,
        default_value: T,
        zoom_range: Range<f32>,
        feature_map: Option<Box<FeatureVertexRanges>>,
        vertex_data: InterleavedVertexData,
    },
}

/// Where a binder's values are in the interleaved vertex: not yet placed,
/// or at a byte offset.
#[derive(Clone, Debug, mln_wire::Wire, PartialEq, Eq)]
pub enum InterleavedVertexData {
    Uninitialized,
    Interleaved { offset: usize },
}

impl InterleavedVertexData {
    /// The byte offset of the values, once they are placed.
    #[must_use]
    pub fn offset(&self) -> Option<usize> {
        match self {
            Self::Uninitialized => None,
            Self::Interleaved { offset } => Some(*offset),
        }
    }
}

impl<T> PaintPropertyBinderKind<T> {
    fn vertex_offset(&self) -> Option<usize> {
        match self {
            Self::Constant { .. } => None,
            Self::SourceFunction { vertex_data, .. } | Self::CompositeFunction { vertex_data, .. } => {
                vertex_data.offset()
            }
        }
    }
}

impl<T> PaintPropertyBinderKind<T>
where
    PropertyExpression<T>: PartialEq,
{
    /// Whether the kind is of `value`, as [`of`](Self::of) makes it: any
    /// constant, which a draw takes from the frame's values, or the
    /// expression.
    fn is_of(&self, value: &Evaluated<T>) -> bool {
        match (self, value) {
            (Self::Constant { .. }, Evaluated::Constant(_) | Evaluated::CrossFaded(_)) => true,
            (
                Self::SourceFunction { expression, .. } | Self::CompositeFunction { expression, .. },
                Evaluated::PerFeature { expression: other, .. },
            ) => expression == other,
            _ => false,
        }
    }
}

impl<T: BinderValue> PaintPropertyBinderKind<T> {
    /// The kind of `value`, a property evaluated for a tile at `zoom`; of a
    /// transition, the kind of the value it goes to.
    fn of(value: &Evaluated<T>, zoom: f32) -> Self {
        match value {
            Evaluated::Constant(constant) | Evaluated::CrossFaded(Faded { to: constant, .. }) => {
                PaintPropertyBinderKind::Constant { constant: constant.clone() }
            }
            Evaluated::PerFeature { expression, default } => {
                let default_value = default.clone();
                if expression.is_zoom_constant() {
                    PaintPropertyBinderKind::SourceFunction {
                        expression: expression.clone(),
                        default_value,
                        feature_map: None,
                        vertex_data: InterleavedVertexData::Uninitialized,
                    }
                } else {
                    PaintPropertyBinderKind::CompositeFunction {
                        expression: expression.clone(),
                        default_value,
                        zoom_range: Range::new(zoom, zoom + 1.0),
                        feature_map: None,
                        vertex_data: InterleavedVertexData::Uninitialized,
                    }
                }
            }
            Evaluated::Transition(transition) => Self::of(&transition.to, zoom),
        }
    }

    /// The words of both zooms' values of the vertex `index` of `data`, the
    /// vertices of a buffer of `stride`, at `offset`: a constant's value
    /// twice, a source function's one value twice, or a composite
    /// function's two.
    fn words(&self, data: &[u8], stride: usize, offset: usize, index: usize) -> [f32; 4] {
        let float = |i: usize| {
            let start = stride * index + offset + 4 * i;
            data.get(start..start + 4).map_or(0.0, bytemuck::pod_read_unaligned::<f32>)
        };
        let d = T::DIMENSIONS;
        match self {
            Self::Constant { constant } => zoom_stop_values(constant, constant),
            Self::SourceFunction { .. } => std::array::from_fn(|i| if i < 2 * d { float(i % d) } else { 0.0 }),
            Self::CompositeFunction { .. } => std::array::from_fn(|i| if i < 2 * d { float(i) } else { 0.0 }),
        }
    }

    /// Writes the values of `feature` for the vertices `vertices` at `offset`
    /// of `buffer`, adding them to `statistics`, and returns their words: a
    /// source function's one value, a composite function's two; none for a
    /// constant.
    fn write(
        &self,
        statistics: &mut PaintPropertyStatistics<T>,
        buffer: &mut InterleavedVertexBuffer,
        offset: usize,
        vertices: std::ops::Range<usize>,
        feature: &dyn GeometryTileFeature,
        inputs: &EvaluationContext<'_>,
    ) -> Option<[f32; 4]> {
        match self {
            Self::Constant { .. } => None,
            Self::SourceFunction { expression, default_value, .. } => {
                let evaluated = expression
                    .evaluate(&EvaluationContext { feature: Some(feature), ..*inputs }, default_value.clone());
                statistics.add(&evaluated);
                let value = evaluated.attribute_value();
                // The base attribute only.
                buffer.fill(vertices, offset, bytemuck::cast_slice(&value[..T::DIMENSIONS]));
                let mut words = [0.0; 4];
                words[..T::DIMENSIONS].copy_from_slice(&value[..T::DIMENSIONS]);
                Some(words)
            }
            Self::CompositeFunction { expression, default_value, zoom_range, .. } => {
                let at =
                    |zoom: f32| EvaluationContext { zoom: Some(f64::from(zoom)), feature: Some(feature), ..*inputs };
                let min = expression.evaluate(&at(zoom_range.min), default_value.clone());
                let max = expression.evaluate(&at(zoom_range.max), default_value.clone());
                statistics.add(&min);
                statistics.add(&max);
                let value = zoom_stop_values(&min, &max);
                buffer.fill(vertices, offset, bytemuck::cast_slice(&value[..2 * T::DIMENSIONS]));
                Some(value)
            }
        }
    }
}

impl<T: Clone + ValueConverter> PaintPropertyBinderKind<T> {
    fn update(
        &self,
        states: &crate::layer::bucket::FeatureStates,
        layer: &TileLayer<'_>,
        mut write: impl FnMut(std::ops::Range<usize>, T, Option<T>),
    ) {
        let (expression, default_value, feature_map, zoom) = match self {
            Self::Constant { .. } => return,
            Self::SourceFunction { expression, default_value, feature_map, .. } => {
                (expression, default_value, feature_map, None)
            }
            Self::CompositeFunction { expression, default_value, feature_map, zoom_range, .. } => {
                (expression, default_value, feature_map, Some(zoom_range))
            }
        };
        let Some(map) = feature_map else { return };
        for (id, state) in states {
            let Some(positions) = map.ranges.get(id) else { continue };
            for pos in positions {
                let Ok(feature) = layer.feature(pos.feature_index) else { continue };
                let inputs = EvaluationContext::from_feature(Some(&feature))
                    .with_feature_state(Some(state))
                    .with_canonical_tile_id(Some(&map.canonical))
                    .with_world(Some(&map.world));
                let evaluate = |zoom| expression.evaluate(&EvaluationContext { zoom, ..inputs }, default_value.clone());
                let min = evaluate(zoom.map(|range| f64::from(range.min)));
                let max = zoom.map(|range| evaluate(Some(f64::from(range.max))));
                write(pos.start..pos.end, min, max);
            }
        }
    }
}

/// The binder of a data-driven paint property of a single attribute: its
/// constant, or each feature's value, or each feature's values at the two
/// zooms its expression interpolates between, in the bucket's interleaved
/// vertices, with their statistics.
#[derive(Clone, Debug, mln_wire::Wire)]
pub struct PaintPropertyBinder<T> {
    pub(crate) kind: PaintPropertyBinderKind<T>,
    /// The kind of the value a transition comes from, which the draws mix
    /// with `kind`'s for each feature ([`RowsTransition`]), until it ends.
    pub(crate) prior: Option<PaintPropertyBinderKind<T>>,
    /// Of a transition that started from another, still running: the kind
    /// of the value that one comes from. The draws mix it with `prior`'s
    /// first, as far as that one has come.
    pub(crate) earlier: Option<Box<PaintPropertyBinderKind<T>>>,
    pub statistics: PaintPropertyStatistics<T>,
    /// Whether every feature of the tile wrote the same values.
    pub(crate) tile: TileValue,
}

/// The values a binder wrote for the features of its tile: none yet, the
/// same ones for every feature (its words, as a row holds them, both zooms'),
/// or different ones.
#[derive(Clone, Copy, Debug, Default, PartialEq, mln_wire::Wire)]
pub(crate) enum TileValue {
    #[default]
    None,
    Single([f32; 4]),
    Varies,
}

impl TileValue {
    /// Adds `value`, a feature's words, to the values of the tile.
    fn add(&mut self, value: [f32; 4]) {
        *self = match *self {
            TileValue::None => TileValue::Single(value),
            TileValue::Single(single) if single == value => TileValue::Single(single),
            _ => TileValue::Varies,
        };
    }
}

impl<T: BinderValue> PaintPropertyBinder<T> {
    /// The binder of `value`, a property evaluated for a tile at `zoom`.
    /// A transition's binder has the kinds of both its values, and no tile
    /// value: its features' values change each frame.
    pub fn create(value: &Evaluated<T>, zoom: f32) -> Self {
        let (kind, prior, earlier) = match value {
            Evaluated::Transition(transition) => {
                let (from, earlier) = match &transition.from {
                    Evaluated::Transition(running) => {
                        (&running.to, Some(Box::new(PaintPropertyBinderKind::of(&running.from, zoom))))
                    }
                    from => (from, None),
                };
                (
                    PaintPropertyBinderKind::of(&transition.to, zoom),
                    Some(PaintPropertyBinderKind::of(from, zoom)),
                    earlier,
                )
            }
            value => (PaintPropertyBinderKind::of(value, zoom), None, None),
        };
        let tile = if prior.is_some() { TileValue::Varies } else { TileValue::None };
        PaintPropertyBinder { kind, prior, earlier, statistics: PaintPropertyStatistics::default(), tile }
    }

    /// Whether the binder holds the values of `value`: its kind is of it,
    /// or of a transition, its kinds are of its ends, and of the ends of
    /// the transition it started from while that one runs. A transition
    /// that ended here holds the value it went to.
    pub fn holds_value(&self, value: &Evaluated<T>) -> bool {
        match (value, &self.prior) {
            (Evaluated::Transition(transition), Some(prior)) => {
                self.kind.is_of(&transition.to)
                    && match &transition.from {
                        Evaluated::Transition(running) => {
                            prior.is_of(&running.to)
                                && self.earlier.as_ref().is_some_and(|earlier| earlier.is_of(&running.from))
                        }
                        from => prior.is_of(from),
                    }
            }
            (Evaluated::Transition(transition), None) => self.kind.is_of(&transition.to),
            (value, _) => self.kind.is_of(value),
        }
    }

    /// Where the binder's values are in a vertex: its kind's, or the prior
    /// kind's of a transition from values that differ by feature to a
    /// constant.
    fn offset(&self) -> Option<usize> {
        self.kind
            .vertex_offset()
            .or_else(|| self.prior.as_ref()?.vertex_offset())
            .or_else(|| self.earlier.as_ref()?.vertex_offset())
    }

    /// Writes the values `feature` transitions from into `prior`, the
    /// buffer of the values a transition comes from, as
    /// [`populate_vertex_vector`](Self::populate_vertex_vector) writes the
    /// values it goes to; or, if `earlier`, those of the transition it
    /// started from.
    fn populate_prior_vector(
        &mut self,
        prior: &mut InterleavedVertexBuffer,
        cx: &PopulateContext<'_>,
        inputs: &EvaluationContext<'_>,
        earlier: bool,
    ) {
        let Some(kind) = (if earlier { self.earlier.as_deref_mut() } else { self.prior.as_mut() }) else { return };
        let Some(offset) = kind.vertex_offset() else { return };
        let elements = prior.vertex_count;
        kind.write(&mut self.statistics, prior, offset, elements..cx.length, cx.feature, inputs);
        kind.map_feature(cx, elements);
    }

    /// Rewrites the values a transition comes from that depend on feature
    /// state, in `prior`, as
    /// [`update_vertex_vectors`](Self::update_vertex_vectors) does those it
    /// goes to; or, if `earlier`, those of the transition it started from.
    fn update_prior_vectors(
        &mut self,
        prior: &mut InterleavedVertexBuffer,
        states: &crate::layer::bucket::FeatureStates,
        layer: &TileLayer<'_>,
        earlier: bool,
    ) {
        if let Some(kind) = if earlier { self.earlier.as_deref() } else { self.prior.as_ref() } {
            kind.update_vectors(&mut self.statistics, prior, states, layer);
        }
    }

    /// Writes into `shown` the values the draws read for `value`, the
    /// property's this frame: of a transition between the values the
    /// binder was laid out for, the way from those of `prior` to those of
    /// `target` that it has come, with constants as the frame has them;
    /// else those of `target`. A transition that started from another
    /// starts from the mix of `earlier`'s and `prior`'s as far as that one
    /// has come. Returns whether it mixed.
    fn mix_vectors(
        &self,
        shown: &mut InterleavedVertexBuffer,
        prior: Option<&InterleavedVertexBuffer>,
        earlier: Option<&InterleavedVertexBuffer>,
        target: &InterleavedVertexBuffer,
        value: &dyn std::any::Any,
    ) -> bool {
        let Some(offset) = self.offset() else { return false };
        let value = value.downcast_ref::<Evaluated<T>>();
        // A transition retargeted since the binder was made, to another
        // value, shows the value the binder goes to, until its bucket
        // writes the new one's values.
        let transition = match (value, &self.prior) {
            (Some(value @ Evaluated::Transition(transition)), Some(prior)) if self.holds_value(value) => {
                Some((transition, prior))
            }
            _ => None,
        };
        let constant_words = |value: &Evaluated<T>| value.constant().map(|c| zoom_stop_values(&c, &c));
        let words_of = |kind: &PaintPropertyBinderKind<T>, constant: Option<[f32; 4]>, data: &[u8], index| match (
            kind, constant,
        ) {
            (PaintPropertyBinderKind::Constant { .. }, Some(words)) => words,
            _ => kind.words(data, target.stride, offset, index),
        };
        let (stride, words) = (target.stride, 2 * T::DIMENSIONS);
        let target_data = target.shared_vertex_vector.data();
        let prior_data = prior.map(|prior| prior.shared_vertex_vector.data());
        let earlier_data = earlier.map(|earlier| earlier.shared_vertex_vector.data());
        // Where each end of the transition the values come from is, with
        // its constant as the frame has it: the values come from the second
        // end, or from the way to it from the first that a transition still
        // running has come.
        let from = transition.map(|(transition, prior)| {
            let (first, second) = match (&transition.from, &self.earlier) {
                (Evaluated::Transition(running), Some(earlier)) => (
                    Some((earlier, constant_words(&running.from), running.progress)),
                    (prior, constant_words(&running.to)),
                ),
                (Evaluated::Transition(running), None) => (None, (prior, constant_words(&running.to))),
                (from, _) => (None, (prior, constant_words(from))),
            };
            (transition.progress, first, second)
        });
        // The constant the values go to, as the frame has it, also at the
        // write that ends a transition.
        let to_constant = match transition {
            Some((transition, _)) => constant_words(&transition.to),
            None => value.and_then(constant_words),
        };
        let data = shown.shared_vertex_vector.get_mut();
        for index in 0..target.vertex_count {
            let to = words_of(&self.kind, to_constant, &target_data, index);
            let value = match from {
                Some((progress, first, (kind, constant))) => {
                    let prior = prior_data.as_deref().unwrap_or_default();
                    let mut from = words_of(kind, constant, prior, index);
                    if let Some((earlier_kind, earlier_constant, earlier_progress)) = first {
                        let earlier = earlier_data.as_deref().unwrap_or_default();
                        let start = words_of(earlier_kind, earlier_constant, earlier, index);
                        from = T::mix_words(start, from, earlier_progress);
                    }
                    T::mix_words(from, to, progress)
                }
                None => to,
            };
            let start = stride * index + offset;
            if let Some(slot) = data.get_mut(start..start + 4 * words) {
                slot.copy_from_slice(bytemuck::cast_slice(&value[..words]));
            }
        }
        from.is_some()
    }

    /// The size in bytes of the zoom-interpolated vertex: `2 * DIMENSIONS`
    /// floats.
    fn zoom_interpolated_size() -> usize {
        2 * T::DIMENSIONS * 4
    }

    /// Adds the binder's zoom-interpolated vertex to the vertex format. The
    /// constant binder has no vertex data and does nothing.
    ///
    /// A source function writes only its first `DIMENSIONS` floats and its
    /// attribute reads only those, but it keeps room for both zoom stops:
    /// the shaders that pull paint values from the vertices by offset (fill
    /// outlines, fill-extrusion walls) read `2 * DIMENSIONS` floats of
    /// every property and mix them by the property's interpolation factor,
    /// which is 0 for a source function, so the unused floats must be there
    /// and finite.
    /// A transition's two kinds share their place, which either that
    /// differs by feature takes.
    pub(crate) fn set_interleaved_buffer(&mut self, buffer: &mut InterleavedVertexBuffer) {
        let has_values = |kind: &PaintPropertyBinderKind<T>| !matches!(kind, PaintPropertyBinderKind::Constant { .. });
        if !has_values(&self.kind)
            && !self.prior.as_ref().is_some_and(has_values)
            && !self.earlier.as_deref().is_some_and(has_values)
        {
            return;
        }
        // At a multiple of its size, so that a row reads it from one texel
        // (`draw::rows`).
        let size = Self::zoom_interpolated_size();
        let new_vertex_offset = buffer.extend_vertex_format(size, size);
        for kind in std::iter::once(&mut self.kind).chain(self.prior.as_mut()).chain(self.earlier.as_deref_mut()) {
            if let PaintPropertyBinderKind::SourceFunction { vertex_data, .. }
            | PaintPropertyBinderKind::CompositeFunction { vertex_data, .. } = kind
                && matches!(vertex_data, InterleavedVertexData::Uninitialized)
            {
                *vertex_data = InterleavedVertexData::Interleaved { offset: new_vertex_offset };
            }
        }
    }

    pub(crate) fn vertex_count(&self, buffer: &InterleavedVertexBuffer) -> usize {
        if self.offset().is_some() { buffer.vertex_count } else { 0 }
    }

    pub(crate) fn is_interpolated(&self) -> bool {
        matches!(self.kind, PaintPropertyBinderKind::CompositeFunction { .. })
    }

    fn populate_vertex_vector(&mut self, buffer: &mut InterleavedVertexBuffer, cx: &PopulateContext<'_>) {
        let feature = cx.feature;
        let length = cx.length;
        let inputs = EvaluationContext::default()
            .with_formatted_section(Some(cx.formatted_section))
            .with_canonical_tile_id(Some(cx.canonical))
            .with_world(Some(cx.world));
        let Some(vertex_offset) = self.kind.vertex_offset() else { return };
        let elements = self.vertex_count(buffer);
        if let Some(words) =
            self.kind.write(&mut self.statistics, buffer, vertex_offset, elements..length, feature, &inputs)
        {
            self.tile.add(words);
        }
        self.kind.map_feature(cx, elements);
    }

    /// Rewrites the values that depend on feature state for `states`, the
    /// states of the features of `layer`, in `buffer`.
    pub(crate) fn update_vertex_vectors(
        &mut self,
        buffer: &mut InterleavedVertexBuffer,
        states: &crate::layer::bucket::FeatureStates,
        layer: &TileLayer<'_>,
    ) {
        self.kind.update_vectors(&mut self.statistics, buffer, states, layer);
    }
}

impl<T: BinderValue> PaintPropertyBinderKind<T> {
    fn map_feature(&mut self, cx: &PopulateContext<'_>, elements: usize) {
        let (expression, feature_map) = match self {
            PaintPropertyBinderKind::Constant { .. } => return,
            PaintPropertyBinderKind::SourceFunction { expression, feature_map, .. }
            | PaintPropertyBinderKind::CompositeFunction { expression, feature_map, .. } => (expression, feature_map),
        };
        if expression.expression().has(Dependency::FEATURE_STATE) {
            FeatureVertexRanges::record(feature_map, cx, elements);
        }
    }

    /// Rewrites the values in `buffer` that depend on feature state for
    /// `states`, the states of the features of `layer`, adding them to
    /// `statistics`.
    fn update_vectors(
        &self,
        statistics: &mut PaintPropertyStatistics<T>,
        buffer: &mut InterleavedVertexBuffer,
        states: &crate::layer::bucket::FeatureStates,
        layer: &TileLayer<'_>,
    ) {
        let Some(offset) = self.vertex_offset() else { return };
        self.update(states, layer, |range, min, max| {
            statistics.add(&min);
            if let Some(max) = max {
                statistics.add(&max);
                let values = zoom_stop_values(&min, &max);
                buffer.fill(range, offset, bytemuck::cast_slice(&values[..2 * T::DIMENSIONS]));
            } else {
                let values = min.attribute_value();
                buffer.fill(range, offset, bytemuck::cast_slice(&values[..T::DIMENSIONS]));
            }
        });
    }
}

impl<T: BinderValue> PaintPropertyBinder<T> {
    /// The largest value the binder holds for its features: its constant,
    /// or the largest it evaluated for them at either zoom stop. `None` for
    /// value types without statistics, and before any feature is added.
    #[must_use]
    pub fn max(&self) -> Option<f32> {
        match &self.kind {
            PaintPropertyBinderKind::Constant { constant } => constant.statistic(),
            PaintPropertyBinderKind::SourceFunction { .. } | PaintPropertyBinderKind::CompositeFunction { .. } => {
                self.statistics.max()
            }
        }
    }

    /// The smallest value the binder evaluated for its data-driven features at
    /// either zoom stop; `None` for constant binders (whose live value comes
    /// from the layer's evaluation), value types without statistics, and
    /// before any feature is added.
    #[must_use]
    pub fn data_min(&self) -> Option<f32> {
        match &self.kind {
            PaintPropertyBinderKind::Constant { .. } => None,
            PaintPropertyBinderKind::SourceFunction { .. } | PaintPropertyBinderKind::CompositeFunction { .. } => {
                self.statistics.min()
            }
        }
    }

    /// The words every feature of the tile wrote, both zooms', where they
    /// all wrote the same ones and no feature state can change them: what a
    /// draw can take once rather than from each feature's row.
    #[must_use]
    pub fn tile_value(&self) -> Option<[f32; 4]> {
        match (&self.kind, self.tile) {
            (
                PaintPropertyBinderKind::SourceFunction { expression, .. }
                | PaintPropertyBinderKind::CompositeFunction { expression, .. },
                TileValue::Single(value),
            ) if !expression.expression().has(Dependency::FEATURE_STATE) => Some(value),
            _ => None,
        }
    }

    /// The factor that interpolates between the vertex's two zoom stops; 0
    /// unless the binder is a composite function, or transitions from one.
    pub fn interpolation_factor(&self, current_zoom: f32) -> f32 {
        let kind = match (&self.kind, &self.prior) {
            (PaintPropertyBinderKind::CompositeFunction { .. }, _) | (_, None) => &self.kind,
            (_, Some(prior)) => prior,
        };
        match kind {
            PaintPropertyBinderKind::Constant { .. } | PaintPropertyBinderKind::SourceFunction { .. } => 0.0,
            PaintPropertyBinderKind::CompositeFunction { expression, zoom_range, .. } => {
                let possibly_rounded_zoom =
                    if expression.use_integer_zoom() { current_zoom.floor() } else { current_zoom };

                let zoom_range = Range::new(f64::from(zoom_range.min), f64::from(zoom_range.max));
                let t = expression.interpolation_factor(zoom_range, f64::from(possibly_rounded_zoom));
                mln_style::math::fmaxf(0.0, mln_style::math::fminf(1.0, t))
            }
        }
    }

    /// Where the property's attribute reads its values in `shared`, the
    /// vertices of `buffer`; `None` without values.
    pub(crate) fn apply_paint_property(&self, buffer: &InterleavedVertexBuffer) -> Option<(AttributeDataType, u32)> {
        if let Some(vertex_offset) = self.offset() {
            let data_type = if self.is_interpolated() { T::INTERPOLATED_DATA_TYPE } else { T::BASE_DATA_TYPE };
            Some((data_type, vertex_offset as u32))
        } else {
            // Without an interleaved buffer there are no vertices to read.
            debug_assert_eq!(self.vertex_count(buffer), 0);
            None
        }
    }
}

/// Paint binder for a data-driven dynamic `Enum` property, mapping evaluated
/// string variant labels to 0-based `f32` indices (`Float`, or `Float2` when
/// zoom-dependent).
#[derive(Clone, Debug, mln_wire::Wire)]
pub struct EnumPaintPropertyBinder {
    kind: PaintPropertyBinderKind<String>,
    variants: Vec<String>,
    default_index: u32,
}

impl EnumPaintPropertyBinder {
    /// Creates an enum binder for `value` at tile `zoom`.
    #[must_use]
    pub fn create<S: AsRef<str>>(value: &Evaluated<String>, zoom: f32, variants: &[S], default_index: u32) -> Self {
        let kind = match value {
            Evaluated::Transition(transition) => return Self::create(&transition.to, zoom, variants, default_index),
            Evaluated::Constant(constant) | Evaluated::CrossFaded(Faded { to: constant, .. }) => {
                PaintPropertyBinderKind::Constant { constant: constant.clone() }
            }
            Evaluated::PerFeature { expression, default } => {
                if expression.is_zoom_constant() {
                    PaintPropertyBinderKind::SourceFunction {
                        expression: expression.clone(),
                        default_value: default.clone(),
                        feature_map: None,
                        vertex_data: InterleavedVertexData::Uninitialized,
                    }
                } else {
                    PaintPropertyBinderKind::CompositeFunction {
                        expression: expression.clone(),
                        default_value: default.clone(),
                        zoom_range: Range::new(zoom, zoom + 1.0),
                        feature_map: None,
                        vertex_data: InterleavedVertexData::Uninitialized,
                    }
                }
            }
        };
        Self { kind, variants: variants.iter().map(|s| s.as_ref().to_owned()).collect(), default_index }
    }

    fn resolve(&self, label: &str) -> f32 {
        self.variants.iter().position(|v| v == label).map_or(self.default_index, |i| i as u32) as f32
    }

    /// Zoom interpolation factor; 0 unless this is a composite expression.
    #[must_use]
    pub fn interpolation_factor(&self, current_zoom: f32) -> f32 {
        match &self.kind {
            PaintPropertyBinderKind::Constant { .. } | PaintPropertyBinderKind::SourceFunction { .. } => 0.0,
            PaintPropertyBinderKind::CompositeFunction { expression, zoom_range, .. } => {
                let possibly_rounded_zoom =
                    if expression.use_integer_zoom() { current_zoom.floor() } else { current_zoom };
                let zoom_range = Range::new(f64::from(zoom_range.min), f64::from(zoom_range.max));
                let t = expression.interpolation_factor(zoom_range, f64::from(possibly_rounded_zoom));
                mln_style::math::fmaxf(0.0, mln_style::math::fminf(1.0, t))
            }
        }
    }
}

impl PaintPropertyBinderBase for EnumPaintPropertyBinder {
    fn set_interleaved(&mut self, buffer: &mut InterleavedVertexBuffer) {
        // Room for both zooms' values, as `PaintPropertyBinder` keeps, so
        // that a row reads two words of either.
        let vertex_data = match &mut self.kind {
            PaintPropertyBinderKind::Constant { .. } => return,
            PaintPropertyBinderKind::SourceFunction { vertex_data, .. }
            | PaintPropertyBinderKind::CompositeFunction { vertex_data, .. } => vertex_data,
        };
        let size = 2 * size_of::<f32>();
        let new_vertex_offset = buffer.extend_vertex_format(size, size);
        if matches!(vertex_data, InterleavedVertexData::Uninitialized) {
            *vertex_data = InterleavedVertexData::Interleaved { offset: new_vertex_offset };
        }
    }

    fn populate(&mut self, buffer: &mut InterleavedVertexBuffer, cx: &PopulateContext<'_>) {
        let Some(vertex_offset) = self.kind.vertex_offset() else { return };
        let elements = self.binder_vertex_count(buffer);
        let inputs = EvaluationContext::default()
            .with_formatted_section(Some(cx.formatted_section))
            .with_canonical_tile_id(Some(cx.canonical))
            .with_world(Some(cx.world));
        let Self { kind, variants, default_index } = self;
        let resolve =
            |label: &str| variants.iter().position(|v| v == label).map_or(*default_index, |i| i as u32) as f32;
        let (expression, feature_map) = match kind {
            PaintPropertyBinderKind::Constant { .. } => return,
            PaintPropertyBinderKind::SourceFunction { expression, default_value, feature_map, .. } => {
                let evaluated = expression
                    .evaluate(&EvaluationContext { feature: Some(cx.feature), ..inputs }, default_value.clone());
                let val = [resolve(&evaluated)];
                buffer.fill(elements..cx.length, vertex_offset, bytemuck::cast_slice(&val));
                (expression, feature_map)
            }
            PaintPropertyBinderKind::CompositeFunction {
                expression, default_value, zoom_range, feature_map, ..
            } => {
                let at =
                    |zoom: f32| EvaluationContext { zoom: Some(f64::from(zoom)), feature: Some(cx.feature), ..inputs };
                let min = expression.evaluate(&at(zoom_range.min), default_value.clone());
                let max = expression.evaluate(&at(zoom_range.max), default_value.clone());
                let vals = [resolve(&min), resolve(&max)];
                buffer.fill(elements..cx.length, vertex_offset, bytemuck::cast_slice(&vals));
                (expression, feature_map)
            }
        };
        if expression.expression().has(Dependency::FEATURE_STATE) {
            FeatureVertexRanges::record(feature_map, cx, elements);
        }
    }

    fn update_vectors(
        &mut self,
        buffer: &mut InterleavedVertexBuffer,
        states: &crate::layer::bucket::FeatureStates,
        layer: &TileLayer<'_>,
    ) {
        let Some(offset) = self.kind.vertex_offset() else { return };
        self.kind.update(states, layer, |range, min, max| {
            let first = self.resolve(&min);
            if let Some(max) = max {
                buffer.fill(range, offset, bytemuck::cast_slice(&[first, self.resolve(&max)]));
            } else {
                buffer.fill(range, offset, bytemuck::bytes_of(&first));
            }
        });
    }

    fn depends_on_feature_state(&self) -> bool {
        match &self.kind {
            PaintPropertyBinderKind::Constant { .. } => false,
            PaintPropertyBinderKind::SourceFunction { expression, .. }
            | PaintPropertyBinderKind::CompositeFunction { expression, .. } => {
                expression.expression().has(Dependency::FEATURE_STATE)
            }
        }
    }

    fn holds(&self, value: &dyn std::any::Any) -> bool {
        let Some(mut value) = value.downcast_ref::<Evaluated<String>>() else {
            return false;
        };
        // An enum takes the value a transition goes to.
        if let Evaluated::Transition(transition) = value {
            value = &transition.to;
        }
        self.kind.is_of(value)
    }

    fn binder_vertex_count(&self, buffer: &InterleavedVertexBuffer) -> usize {
        if self.kind.vertex_offset().is_some() { buffer.vertex_count } else { 0 }
    }

    fn attribute(&self, buffer: &InterleavedVertexBuffer, _index: usize) -> Option<(AttributeDataType, u32)> {
        if let Some(vertex_offset) = self.kind.vertex_offset() {
            let data_type = match &self.kind {
                PaintPropertyBinderKind::CompositeFunction { .. } => AttributeDataType::Float2,
                _ => AttributeDataType::Float,
            };
            Some((data_type, vertex_offset as u32))
        } else {
            debug_assert_eq!(self.binder_vertex_count(buffer), 0);
            None
        }
    }
}

/// The data of a cross-faded `PaintPropertyBinder` subclass.
#[derive(Clone, Debug, mln_wire::Wire)]
pub(crate) enum CrossFadedPaintPropertyBinderKind<T> {
    Constant {
        constant: Faded<T>,
    },
    Composite {
        expression: PropertyExpression<T>,
        default_value: T,
        zoom_range: Range<f32>,
        vertex_data: InterleavedVertexData,
        /// The number of vertices `populate_vertex_vector` has written. It
        /// lags the buffer's count when a feature's patterns are missing,
        /// so the next feature's pattern also covers those vertices.
        #[wire(skip)]
        populated_count: usize,
    },
}

impl<T> CrossFadedPaintPropertyBinderKind<T> {
    fn vertex_offset(&self) -> Option<usize> {
        match self {
            Self::Constant { .. } => None,
            Self::Composite { vertex_data, .. } => vertex_data.offset(),
        }
    }
}

/// The binder of a `*-pattern` property. A feature's vertex holds its image's
/// place in the atlas, four `f32`s that both the from and the to attributes
/// read, then the image's pixel ratio, an `f32`, which a third attribute reads
/// where the layer's shaders size the pattern by it.
#[derive(Clone, Debug, mln_wire::Wire)]
pub struct CrossFadedPaintPropertyBinder<T> {
    pub(crate) kind: CrossFadedPaintPropertyBinderKind<T>,
}

/// The size of a pattern vertex: the image's four `f32`s, then its pixel
/// ratio, which the pair of words after them holds, so that a row reads it
/// as it reads a number.
const PATTERN_VERTEX_SIZE: usize = PATTERN_PIXEL_RATIO_OFFSET + 2 * size_of::<f32>();

/// Where a pattern vertex holds its image's pixel ratio.
const PATTERN_PIXEL_RATIO_OFFSET: usize = 4 * size_of::<f32>();

/// A pattern vertex of `tlbr`, an image's place in its atlas, and its
/// `pixel_ratio`.
fn pattern_vertex(tlbr: [u16; 4], pixel_ratio: f32) -> [u8; PATTERN_VERTEX_SIZE] {
    let mut vertex = [0; PATTERN_VERTEX_SIZE];
    let tlbr = tlbr.map(f32::from);
    vertex[..PATTERN_PIXEL_RATIO_OFFSET].copy_from_slice(bytemuck::cast_slice(&tlbr));
    vertex[PATTERN_PIXEL_RATIO_OFFSET..PATTERN_PIXEL_RATIO_OFFSET + 4].copy_from_slice(&pixel_ratio.to_ne_bytes());
    vertex
}

impl CrossFadedPaintPropertyBinder<Image> {
    /// The binder of `value`, a pattern property evaluated for a tile at
    /// `zoom`.
    #[must_use]
    pub fn create(value: &Evaluated<Image>, zoom: f32) -> Self {
        let kind = match value {
            Evaluated::Transition(transition) => return Self::create(&transition.to, zoom),
            Evaluated::Constant(constant) => CrossFadedPaintPropertyBinderKind::Constant {
                constant: Faded { from: constant.clone(), to: constant.clone() },
            },
            Evaluated::CrossFaded(constant) => {
                CrossFadedPaintPropertyBinderKind::Constant { constant: constant.clone() }
            }
            Evaluated::PerFeature { expression, default } => CrossFadedPaintPropertyBinderKind::Composite {
                expression: expression.clone(),
                default_value: default.clone(),
                zoom_range: Range::new(zoom, zoom + 1.0),
                vertex_data: InterleavedVertexData::Uninitialized,
                populated_count: 0,
            },
        };
        CrossFadedPaintPropertyBinder { kind }
    }

    /// Adds the binder's vertex data to the vertex format; only the composite
    /// binder has any.
    pub(crate) fn set_interleaved_buffer(&mut self, buffer: &mut InterleavedVertexBuffer) {
        let CrossFadedPaintPropertyBinderKind::Composite { vertex_data, .. } = &mut self.kind else {
            return;
        };
        // The image's place starts a texel of a row (`draw::rows`).
        let new_vertex_offset = buffer.extend_vertex_format(PATTERN_VERTEX_SIZE, 4 * size_of::<f32>());
        if matches!(vertex_data, InterleavedVertexData::Uninitialized) {
            *vertex_data = InterleavedVertexData::Interleaved { offset: new_vertex_offset };
        }
    }

    pub(crate) fn vertex_count(&self, buffer: &InterleavedVertexBuffer) -> usize {
        if self.kind.vertex_offset().is_some() { buffer.vertex_count } else { 0 }
    }

    pub(crate) fn populate_vertex_vector(
        &mut self,
        buffer: &mut InterleavedVertexBuffer,
        length: usize,
        pattern_positions: &ImagePositions,
        pattern_dependencies: Option<&PatternDependency>,
    ) {
        let CrossFadedPaintPropertyBinderKind::Composite { populated_count, vertex_data, .. } = &mut self.kind else {
            return;
        };
        let InterleavedVertexData::Interleaved { offset: vertex_offset } = vertex_data else {
            return;
        };
        match pattern_dependencies {
            Some(dependencies) if !dependencies.mid.is_empty() => {
                if !pattern_positions.is_empty() {
                    // Only the middle pattern reaches the GPU, but a feature
                    // needs all three.
                    let (Some(_), Some(image_mid), Some(_)) = (
                        pattern_positions.get(&dependencies.min),
                        pattern_positions.get(&dependencies.mid),
                        pattern_positions.get(&dependencies.max),
                    ) else {
                        return;
                    };

                    let vertex = pattern_vertex(image_mid.tlbr(), image_mid.pixel_ratio);
                    buffer.fill(*populated_count..length, *vertex_offset, &vertex);
                    *populated_count = (*populated_count).max(length);
                }
            }
            _ => {
                // Unlike other properties with expressions that evaluate to
                // null, the default value for `*-pattern` properties is an
                // empty string and will not have a valid entry in the
                // pattern positions. We still need to populate the attribute
                // buffers to avoid crashes when we try to draw the layer
                // because we don't know at draw time if all features were
                // evaluated to valid pattern dependencies.
                buffer.fill(*populated_count..length, *vertex_offset, &pattern_vertex([0; 4], 1.0));
                *populated_count = (*populated_count).max(length);
            }
        }
    }

    /// The zoom interpolation factors, always (0, 0) for pattern binders.
    #[must_use]
    #[expect(clippy::unused_self, reason = "the call of every binder, which the others' factors read")]
    pub fn interpolation_factor(&self, _current_zoom: f32) -> (f32, f32) {
        (0.0, 0.0)
    }

    /// Where the property's attribute `index` reads the pattern values in
    /// `shared`, the vertices of `buffer`: the from (0) and to (1)
    /// attributes read the same place in the atlas, and the third its pixel
    /// ratio. `None` without values.
    pub(crate) fn apply_paint_property(&self, index: usize) -> Option<(AttributeDataType, u32)> {
        let vertex_offset = self.kind.vertex_offset()?;
        Some(match index {
            0 | 1 => (AttributeDataType::Float4, vertex_offset as u32),
            _ => (AttributeDataType::Float, (vertex_offset + PATTERN_PIXEL_RATIO_OFFSET) as u32),
        })
    }
}

/// Inputs for populating paint property binders for a single feature's vertices.
#[derive(Clone, Copy)]
pub struct PopulateContext<'a> {
    pub feature: &'a dyn GeometryTileFeature,
    pub length: usize,
    pub index: usize,
    pub pattern_positions: &'a ImagePositions,
    pub pattern_dependencies: Option<&'a PatternDependency>,
    pub canonical: &'a CanonicalTileID,
    pub world: &'a WorldMapping,
    pub formatted_section: &'a Value,
}

/// What a layer's set of binders and [`bind_paint_property`] do
/// with either binder enum.
pub trait PaintPropertyBinderBase {
    /// Places the binder's values in `buffer`'s interleaved vertex.
    fn set_interleaved(&mut self, buffer: &mut InterleavedVertexBuffer);
    /// Writes the values of `cx.feature`, the feature at `cx.index`, into
    /// `buffer` for the vertices up to `cx.length`.
    fn populate(&mut self, buffer: &mut InterleavedVertexBuffer, cx: &PopulateContext<'_>);
    /// Rewrites the vertex data that depends on feature state. The default,
    /// for the constant and cross-faded binders, does nothing.
    fn update_vectors(
        &mut self,
        _buffer: &mut InterleavedVertexBuffer,
        _states: &crate::layer::bucket::FeatureStates,
        _layer: &TileLayer<'_>,
    ) {
    }
    /// True if a feature state change rewrites this binder's vertex data.
    fn depends_on_feature_state(&self) -> bool {
        false
    }
    /// Whether the binder's values are on their way from others
    /// ([`RowsTransition`]).
    fn is_transitioning(&self) -> bool {
        false
    }
    /// Whether the values a transition comes from differ by feature, so
    /// that the layout writes them into a buffer of their own.
    fn has_prior_values(&self) -> bool {
        false
    }
    /// Whether the values of the transition that a transition started
    /// from comes from differ by feature, so that the layout writes them
    /// into a buffer of their own too.
    fn has_earlier_values(&self) -> bool {
        false
    }
    /// Writes the values `feature` transitions from into `prior`, as
    /// [`populate`](Self::populate) writes those it goes to; or, if
    /// `earlier`, those that the transition it started from comes from.
    fn populate_prior(&mut self, _prior: &mut InterleavedVertexBuffer, _cx: &PopulateContext<'_>, _earlier: bool) {}
    /// Rewrites the values a transition comes from that depend on feature
    /// state, in `prior`, as [`update_vectors`](Self::update_vectors) does;
    /// or, if `earlier`, those that the transition it started from comes
    /// from.
    fn update_prior_vectors(
        &mut self,
        _prior: &mut InterleavedVertexBuffer,
        _states: &crate::layer::bucket::FeatureStates,
        _layer: &TileLayer<'_>,
        _earlier: bool,
    ) {
    }
    /// Writes into `shown` the values the draws read for `value`, the
    /// property's evaluated value this frame: those of `target`, or of a
    /// transition, the way from those of `prior`, the values it comes from,
    /// mixed with `earlier`'s for a transition that started from another,
    /// to them that it has come. Returns whether it mixed.
    fn mix_transition(
        &self,
        _shown: &mut InterleavedVertexBuffer,
        _prior: Option<&InterleavedVertexBuffer>,
        _earlier: Option<&InterleavedVertexBuffer>,
        _target: &InterleavedVertexBuffer,
        _value: &dyn std::any::Any,
    ) -> bool {
        false
    }
    /// Forgets the values a transition that ended came from.
    fn end_transition(&mut self) {}
    /// Whether the binder holds the values of `value`, the property's
    /// evaluated value now, an `Evaluated` of the binder's type: whether its
    /// bucket can keep them rather than write them again
    /// ([`PaintBinders::repaint`]).
    fn holds(&self, value: &dyn std::any::Any) -> bool;
    /// Whether the binder writes a feature's values from the feature alone,
    /// without what a layout found for it, such as its patterns' images, so
    /// that its bucket can write them again ([`PaintBinders::repaint`]).
    fn repopulates(&self) -> bool {
        true
    }
    /// The number of vertices whose values `buffer` holds for the binder.
    fn binder_vertex_count(&self, buffer: &InterleavedVertexBuffer) -> usize;
    /// How the binder's attribute `index`, in the order of the attribute
    /// names `paint_property_binders!` gives it, reads its values in a vertex
    /// of `buffer`: its format and offset; `None` for a constant.
    fn attribute(&self, buffer: &InterleavedVertexBuffer, index: usize) -> Option<(AttributeDataType, u32)>;
}

impl<T: BinderValue> PaintPropertyBinderBase for PaintPropertyBinder<T> {
    fn set_interleaved(&mut self, buffer: &mut InterleavedVertexBuffer) {
        self.set_interleaved_buffer(buffer);
    }
    /// Writes the values of `cx.feature`, the feature at `cx.index`, into
    /// `buffer` for the vertices up to `cx.length`.
    fn populate(&mut self, buffer: &mut InterleavedVertexBuffer, cx: &PopulateContext<'_>) {
        self.populate_vertex_vector(buffer, cx);
    }
    fn update_vectors(
        &mut self,
        buffer: &mut InterleavedVertexBuffer,
        states: &crate::layer::bucket::FeatureStates,
        layer: &TileLayer<'_>,
    ) {
        self.update_vertex_vectors(buffer, states, layer);
    }
    fn depends_on_feature_state(&self) -> bool {
        match &self.kind {
            PaintPropertyBinderKind::Constant { .. } => false,
            PaintPropertyBinderKind::SourceFunction { expression, .. }
            | PaintPropertyBinderKind::CompositeFunction { expression, .. } => {
                expression.expression().has(Dependency::FEATURE_STATE)
            }
        }
    }
    fn is_transitioning(&self) -> bool {
        self.prior.is_some()
    }
    fn has_prior_values(&self) -> bool {
        self.prior.as_ref().is_some_and(|kind| kind.vertex_offset().is_some())
    }
    fn has_earlier_values(&self) -> bool {
        self.earlier.as_ref().is_some_and(|kind| kind.vertex_offset().is_some())
    }
    fn populate_prior(&mut self, prior: &mut InterleavedVertexBuffer, cx: &PopulateContext<'_>, earlier: bool) {
        let inputs = EvaluationContext::default()
            .with_formatted_section(Some(cx.formatted_section))
            .with_canonical_tile_id(Some(cx.canonical))
            .with_world(Some(cx.world));
        self.populate_prior_vector(prior, cx, &inputs, earlier);
    }
    fn update_prior_vectors(
        &mut self,
        prior: &mut InterleavedVertexBuffer,
        states: &crate::layer::bucket::FeatureStates,
        layer: &TileLayer<'_>,
        earlier: bool,
    ) {
        PaintPropertyBinder::update_prior_vectors(self, prior, states, layer, earlier);
    }
    fn mix_transition(
        &self,
        shown: &mut InterleavedVertexBuffer,
        prior: Option<&InterleavedVertexBuffer>,
        earlier: Option<&InterleavedVertexBuffer>,
        target: &InterleavedVertexBuffer,
        value: &dyn std::any::Any,
    ) -> bool {
        self.mix_vectors(shown, prior, earlier, target, value)
    }
    fn end_transition(&mut self) {
        self.prior = None;
        self.earlier = None;
    }
    fn holds(&self, value: &dyn std::any::Any) -> bool {
        value.downcast_ref::<Evaluated<T>>().is_some_and(|value| self.holds_value(value))
    }
    fn binder_vertex_count(&self, buffer: &InterleavedVertexBuffer) -> usize {
        self.vertex_count(buffer)
    }
    fn attribute(&self, buffer: &InterleavedVertexBuffer, _index: usize) -> Option<(AttributeDataType, u32)> {
        self.apply_paint_property(buffer)
    }
}

impl PaintPropertyBinderBase for CrossFadedPaintPropertyBinder<Image> {
    fn set_interleaved(&mut self, buffer: &mut InterleavedVertexBuffer) {
        self.set_interleaved_buffer(buffer);
    }
    /// Writes the values of `cx.feature`, the feature at `cx.index`, into
    /// `buffer` for the vertices up to `cx.length`.
    fn populate(&mut self, buffer: &mut InterleavedVertexBuffer, cx: &PopulateContext<'_>) {
        self.populate_vertex_vector(buffer, cx.length, cx.pattern_positions, cx.pattern_dependencies);
    }
    fn holds(&self, value: &dyn std::any::Any) -> bool {
        let Some(mut value) = value.downcast_ref::<Evaluated<Image>>() else {
            return false;
        };
        if let Evaluated::Transition(transition) = value {
            value = &transition.to;
        }
        match (&self.kind, value) {
            (CrossFadedPaintPropertyBinderKind::Constant { .. }, Evaluated::Constant(_) | Evaluated::CrossFaded(_)) => {
                true
            }
            (
                CrossFadedPaintPropertyBinderKind::Composite { expression, .. },
                Evaluated::PerFeature { expression: other, .. },
            ) => expression == other,
            _ => false,
        }
    }
    fn repopulates(&self) -> bool {
        matches!(self.kind, CrossFadedPaintPropertyBinderKind::Constant { .. })
    }
    fn binder_vertex_count(&self, buffer: &InterleavedVertexBuffer) -> usize {
        self.vertex_count(buffer)
    }
    fn attribute(&self, _buffer: &InterleavedVertexBuffer, index: usize) -> Option<(AttributeDataType, u32)> {
        self.apply_paint_property(index)
    }
}

/// How a program reads a layer's data-driven paint values ([`PaintBinders`]):
/// the vertices of the values it reads as attributes, and the properties it
/// reads from uniforms instead, which pick its variant
/// ([`Resources::shader_key`](crate::draw::Resources::shader_key)).
#[derive(Clone, Debug, Default)]
pub struct PaintAttributes {
    /// The values' vertices, which a mesh reads beside its own
    /// ([`MeshDesc::vertices`](crate::draw::MeshDesc::vertices), or
    /// `instances` for a draw of instances); `None` where it reads none.
    pub vertices: Option<VertexBinding>,
    pub uniforms: Uniforms,
}

impl PaintAttributes {
    /// The underlying paint vertex buffer, if any attribute reads from it.
    #[must_use]
    pub fn buffer(&self) -> Option<&VertexBuffer> {
        self.vertices.as_ref().map(|binding| &binding.buffer)
    }
}

/// Adds `binder`'s values in `buffer`, the interleaved vertex of the paint
/// values, as the attributes `attributes` to `read`, or records the
/// properties of those names in `uniforms` where the property is constant
/// or has no values.
pub fn bind_paint_property(
    binder: &dyn PaintPropertyBinderBase,
    buffer: &InterleavedVertexBuffer,
    attributes: &[&'static str],
    is_constant: bool,
    read: &mut Vec<VertexAttribute>,
    uniforms: &mut Uniforms,
) {
    if is_constant || binder.binder_vertex_count(buffer) == 0 {
        for &attribute in attributes {
            uniforms.insert(attribute);
        }
    } else {
        read.extend(attributes.iter().enumerate().filter_map(|(index, &name)| {
            let (format, offset) = binder.attribute(buffer, index)?;
            Some(VertexAttribute { name, format, offset })
        }));
    }
}

/// The attributes `read` of `vertices`, the vertices of `buffer`, and
/// `uniforms`: what a layer's set of binders binds.
#[must_use]
pub fn paint_attributes(
    buffer: &InterleavedVertexBuffer,
    vertices: Option<&VertexBuffer>,
    read: Vec<VertexAttribute>,
    uniforms: Uniforms,
) -> PaintAttributes {
    let vertices = vertices.filter(|_| !read.is_empty()).map(|vertices| {
        debug_assert_eq!(vertices.count() / buffer.stride.max(1), buffer.vertex_count);
        VertexBinding::new(vertices, buffer.stride as u32, read)
    });
    PaintAttributes { vertices, uniforms }
}

/// Where some of a layer's binders transition between values at least one
/// of which differs by feature (`Evaluated::Transition`): the draws mix
/// each feature's values each frame, into the binders' buffer, which the
/// draws read as they read values that feature state rewrites.
#[derive(Clone, Debug, Default, mln_wire::Wire)]
pub struct RowsTransition {
    /// The values the transitions come from, where any differs by feature,
    /// at the same places as those they go to.
    pub prior: Option<InterleavedVertexBuffer>,
    /// Of transitions that started from others still running, the values
    /// those come from, where any differs by feature.
    pub earlier: Option<InterleavedVertexBuffer>,
    /// The values they go to, which feature state rewrites while the
    /// binders' buffer holds the mix; taken from it at the first mix.
    pub target: Option<InterleavedVertexBuffer>,
    /// Whether the transitions ended, leaving the values they went to in the
    /// binders' buffer, which stays with the bucket.
    pub ended: bool,
}

/// The features whose values a layer's binders wrote, in the order of the
/// layout's `populate` calls, which a repaint writes them from again
/// ([`PaintBinders::repaint`]).
#[derive(Clone, Debug, Default, mln_wire::Wire)]
pub struct RowFeatures {
    /// Each call's feature, its index in the tile's layer.
    indexes: Vec<u32>,
    /// The rows each call wrote up to.
    lengths: Vec<u32>,
    /// The calls that wrote a formatted section's values, and the sections.
    section_calls: Vec<u32>,
    sections: Vec<Value>,
}

impl RowFeatures {
    /// Records a call that wrote the values of the feature at `index`, in
    /// its text's `section`, up to the row `length`.
    pub fn push(&mut self, index: usize, length: usize, section: &Value) {
        if *section != Value::Null {
            self.section_calls.push(self.indexes.len() as u32);
            self.sections.push(section.clone());
        }
        self.indexes.push(index as u32);
        self.lengths.push(length as u32);
    }

    /// Each call's feature index, rows and section.
    pub fn calls(&self) -> impl Iterator<Item = (usize, usize, &Value)> + '_ {
        let mut sections = self.section_calls.iter().zip(&self.sections).peekable();
        self.indexes.iter().zip(&self.lengths).enumerate().map(move |(call, (&index, &length))| {
            let section =
                sections.next_if(|(at, _)| **at as usize == call).map_or(&Value::Null, |(_, section)| section);
            (index as usize, length as usize, section)
        })
    }
}

/// What a repaint did with a layer's values ([`PaintBinders::repaint`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Repaint {
    /// The binders held the new values already.
    Held,
    /// The binders wrote them.
    Wrote,
    /// The binders can't write them without laying the tile out again.
    Unsupported,
}

impl Repaint {
    /// What repainting both did: the worse of the two.
    #[must_use]
    pub fn and(self, other: Repaint) -> Repaint {
        match (self, other) {
            (Repaint::Unsupported, _) | (_, Repaint::Unsupported) => Repaint::Unsupported,
            (Repaint::Wrote, _) | (_, Repaint::Wrote) => Repaint::Wrote,
            (Repaint::Held, Repaint::Held) => Repaint::Held,
        }
    }
}

/// Where a tile's binders write their values again: the tile's zoom, id,
/// world square, the layer of its data their features are in, and the
/// features' states.
pub struct RepaintTile<'a> {
    pub zoom: f32,
    pub canonical: &'a CanonicalTileID,
    pub world: &'a WorldMapping,
    pub layer: &'a TileLayer<'a>,
    pub states: Option<&'a crate::layer::bucket::FeatureStates>,
}

/// A layer type's binders of its data-driven paint properties, one per
/// property, sharing one [`InterleavedVertexBuffer`]: what
/// `paint_property_binders!` declares.
pub trait PaintBinders: Clone + Send + mln_wire::Wire + 'static {
    /// The evaluated paint values whose data-driven properties the binders
    /// write.
    type Paint: 'static;

    /// The binders of `paint` in a tile at `zoom`.
    fn new(paint: &Self::Paint, zoom: f32) -> Self;

    /// The values, one interleaved vertex per vertex of the bucket.
    fn vertices_mut(&mut self) -> &mut InterleavedVertexBuffer;

    /// Writes the values of `cx.feature`, the feature at `cx.index` of the tile
    /// `cx.canonical` of the world square of `cx.world`, in its text's formatted
    /// section `cx.formatted_section`, with the images of its patterns
    /// `cx.pattern_dependencies` among `cx.pattern_positions`, into the vertices
    /// up to `cx.length`.
    fn populate(&mut self, cx: &PopulateContext<'_>);

    /// Rewrites the values that read feature state for `states`, the states
    /// of the features of `layer`.
    fn feature_state(&mut self, states: &crate::layer::bucket::FeatureStates, layer: &TileLayer<'_>);

    /// Whether a feature state change rewrites the values, or a transition
    /// mixes them: either keeps them with the bucket.
    fn depends_on_feature_state(&self) -> bool;

    /// Mixes the values of the binders that transition, for `paint`, the
    /// layer's values this frame ([`RowsTransition`]). Returns whether it
    /// wrote any.
    fn step_transition(&mut self, paint: &Self::Paint) -> bool;

    /// Whether the binders have a transition that hasn't ended.
    fn transition_pending(&self) -> bool {
        false
    }

    /// Brings the values to `paint`, the layer's values now, without laying
    /// the tile out again: keeps them where the binders hold them already,
    /// or else writes them again for the features the layout wrote, from
    /// `tile`'s data.
    fn repaint(&mut self, _paint: &Self::Paint, _tile: &RepaintTile<'_>) -> Repaint {
        Repaint::Unsupported
    }
}

/// A set of binders `P` for each layer of a layout's group, which their
/// bucket holds.
#[derive(Clone, Debug, mln_wire::Wire)]
#[wire(bound = "P: mln_wire::Wire")]
pub struct LayerBinders<P> {
    /// Each layer's id and binders, in the group's order.
    layers: Vec<(String, P)>,
}

impl<P> Default for LayerBinders<P> {
    /// The binders of no layer.
    fn default() -> Self {
        LayerBinders { layers: Vec::new() }
    }
}

impl<P> LayerBinders<P> {
    /// Creates binders from a pre-built list of `(layer_id, binders)` entries.
    #[must_use]
    pub fn from_layers(layers: Vec<(String, P)>) -> Self {
        LayerBinders { layers }
    }

    /// The binders of the layer `id`, if it is one of the group's.
    #[must_use]
    pub fn get(&self, id: &str) -> Option<&P> {
        self.layers.iter().find(|(layer, _)| layer == id).map(|(_, binders)| binders)
    }

    /// Each layer's binders.
    pub fn values(&self) -> impl Iterator<Item = &P> {
        self.layers.iter().map(|(_, binders)| binders)
    }

    /// Each layer's binders, to change.
    pub fn values_mut(&mut self) -> impl Iterator<Item = &mut P> {
        self.layers.iter_mut().map(|(_, binders)| binders)
    }

    /// Each layer's id and binders, to change.
    pub fn iter_mut(&mut self) -> impl Iterator<Item = (&str, &mut P)> {
        self.layers.iter_mut().map(|(id, binders)| (id.as_str(), binders))
    }
}

impl<P: PaintBinders> LayerBinders<P> {
    /// The binders of each of `layers`, the first of each id, of their
    /// paint values at `zoom`.
    pub fn new<T>(layers: &[std::sync::Arc<crate::layer::layer_type::EvaluatedLayer<T>>], zoom: f32) -> Self
    where
        T: mln_style::layer::StyleLayerType<PaintProperties: mln_style::layer::PaintSet<PossiblyEvaluated = P::Paint>>,
    {
        let mut binders: Vec<(String, P)> = Vec::with_capacity(layers.len());
        for layer in layers {
            if !binders.iter().any(|(id, _)| *id == layer.style.id) {
                binders.push((layer.style.id.clone(), P::new(&layer.paint, zoom)));
            }
        }
        LayerBinders { layers: binders }
    }

    /// Writes `cx.feature`'s values into each layer's binders, with each
    /// layer's of `patterns` among `cx.pattern_positions`, as
    /// [`PaintBinders::populate`] does.
    pub fn populate(&mut self, cx: PopulateContext<'_>, patterns: Option<&PatternLayerMap>) {
        for (id, binders) in &mut self.layers {
            let layer_cx = PopulateContext { pattern_dependencies: patterns.and_then(|p| p.get(id)), ..cx };
            binders.populate(&layer_cx);
        }
    }
}

/// Declares the binders of one layer type's data-driven paint properties: a
/// struct with one binder per property, each with the names of the attributes
/// a program reads its values from (fields in the interleaved vertex order),
/// and the shared `InterleavedVertexBuffer`, and its [`PaintBinders`].
#[macro_export]
macro_rules! paint_property_binders {
    (
        $(#[$meta:meta])*
        pub struct $name:ident for $props:path {
            $($field:ident: $binder:ty => [$($attribute:expr),+]),+ $(,)?
        }
    ) => {
        $(#[$meta])*
        #[derive(Clone, Debug, $crate::__private::mln_wire::Wire)]
        #[wire(crate = $crate::__private::mln_wire)]
        pub(crate) struct $name {
            pub interleaved_vertex_buffer: $crate::layer::binders::InterleavedVertexBuffer,
            pub transition: Option<Box<$crate::layer::binders::RowsTransition>>,
            /// The features the layout wrote the values of, which a repaint
            /// writes them from again; `None` for binders without rows.
            pub features: Option<$crate::layer::binders::RowFeatures>,
            $(pub $field: $binder,)+
        }

        impl $crate::layer::binders::PaintBinders for $name {
            type Paint = $props;

            fn new(properties: &$props, z: f32) -> Self {
                use $crate::layer::binders::PaintPropertyBinderBase as _;
                let mut result = $name {
                    interleaved_vertex_buffer: Default::default(),
                    transition: None,
                    features: None,
                    $($field: <$binder>::create(&properties.$field, z),)+
                };
                $(result.$field.set_interleaved(&mut result.interleaved_vertex_buffer);)+
                if false $(|| result.$field.is_transitioning())+ {
                    let buffer = || $crate::layer::binders::InterleavedVertexBuffer {
                        stride: result.interleaved_vertex_buffer.stride,
                        ..Default::default()
                    };
                    let prior = (false $(|| result.$field.has_prior_values())+).then(buffer);
                    let earlier = (false $(|| result.$field.has_earlier_values())+).then(buffer);
                    result.transition = Some(Box::new($crate::layer::binders::RowsTransition {
                        prior,
                        earlier,
                        ..Default::default()
                    }));
                }
                result
            }

            fn vertices_mut(&mut self) -> &mut $crate::layer::binders::InterleavedVertexBuffer {
                &mut self.interleaved_vertex_buffer
            }

            fn populate(&mut self, cx: &$crate::layer::binders::PopulateContext<'_>) {
                self.features.get_or_insert_with(Default::default).push(cx.index, cx.length, cx.formatted_section);
                let buffer = &mut self.interleaved_vertex_buffer;
                let added = (cx.length - buffer.vertex_count) * buffer.stride;
                let data = buffer.shared_vertex_vector.get_mut();
                data.resize(data.len() + added, 0);

                $($crate::layer::binders::PaintPropertyBinderBase::populate(
                    &mut self.$field,
                    &mut self.interleaved_vertex_buffer,
                    cx,
                );)+

                let buffer = &mut self.interleaved_vertex_buffer;
                buffer.vertex_count += cx.length - buffer.vertex_count;
                // The render thread copies the vector when it builds draws.

                if let Some(transition) = self.transition.as_deref_mut() {
                    let $crate::layer::binders::RowsTransition { prior, earlier, .. } = transition;
                    for (prior, earlier) in [(prior.as_mut(), false), (earlier.as_mut(), true)] {
                        let Some(prior) = prior else { continue };
                        // The rows' stride, which the layout padded since the
                        // binders were made.
                        prior.stride = self.interleaved_vertex_buffer.stride;
                        let added = (cx.length - prior.vertex_count) * prior.stride;
                        let data = prior.shared_vertex_vector.get_mut();
                        data.resize(data.len() + added, 0);
                        $($crate::layer::binders::PaintPropertyBinderBase::populate_prior(
                            &mut self.$field, prior, cx,
                            earlier);)+
                        prior.vertex_count = cx.length;
                    }
                }
            }

            fn feature_state(
                &mut self,
                states: &$crate::layer::bucket::FeatureStates,
                layer: &$crate::tile::TileLayer<'_>,
            ) {
                // Values that moved to the render thread don't depend on
                // feature state (`depends_on_feature_state`).
                if self.interleaved_vertex_buffer.shared_vertex_vector.is_moved() {
                    return;
                }
                // During a transition, the values it goes to, which the next
                // mix reads, and those it comes from.
                let (buffer, prior, earlier) = match self.transition.as_deref_mut() {
                    Some($crate::layer::binders::RowsTransition { target: Some(target), prior, earlier, .. }) => {
                        (target, prior.as_mut(), earlier.as_mut())
                    }
                    Some($crate::layer::binders::RowsTransition { prior, earlier, .. }) => {
                        (&mut self.interleaved_vertex_buffer, prior.as_mut(), earlier.as_mut())
                    }
                    None => (&mut self.interleaved_vertex_buffer, None, None),
                };
                $($crate::layer::binders::PaintPropertyBinderBase::update_vectors(
                    &mut self.$field, buffer, states, layer);)+
                for (prior, earlier) in [(prior, false), (earlier, true)] {
                    if let Some(prior) = prior {
                        $($crate::layer::binders::PaintPropertyBinderBase::update_prior_vectors(
                            &mut self.$field, prior, states, layer, earlier);)+
                    }
                }
            }

            fn depends_on_feature_state(&self) -> bool {
                self.transition.is_some() $(|| $crate::layer::binders::PaintPropertyBinderBase::depends_on_feature_state(
                    &self.$field))+
            }

            fn transition_pending(&self) -> bool {
                self.transition.as_ref().is_some_and(|transition| !transition.ended)
            }

            fn step_transition(&mut self, paint: &$props) -> bool {
                use $crate::layer::binders::PaintPropertyBinderBase as _;
                let $name { interleaved_vertex_buffer: shown, transition, $($field,)+ .. } = self;
                let Some(transition) = transition.as_deref_mut() else {
                    return false;
                };
                if transition.ended || shown.shared_vertex_vector.is_moved() {
                    return false;
                }
                let target = transition.target.get_or_insert_with(|| {
                    // In memory, not in the JS array a worker's buffer
                    // arrived in, which each mix would copy.
                    for prior in [&mut transition.prior, &mut transition.earlier].into_iter().flatten() {
                        prior.shared_vertex_vector.get_mut();
                    }
                    let mut target = shown.clone();
                    target.shared_vertex_vector.get_mut();
                    target
                });
                let mut running = false;
                $(
                    running |= $field.mix_transition(
                        shown,
                        transition.prior.as_ref(),
                        transition.earlier.as_ref(),
                        target,
                        &paint.$field,
                    );
                )+
                if !running {
                    $($field.end_transition();)+
                    transition.prior = None;
                    transition.earlier = None;
                    transition.target = None;
                    transition.ended = true;
                }
                true
            }

            fn repaint(
                &mut self,
                paint: &$props,
                tile: &$crate::layer::binders::RepaintTile<'_>,
            ) -> $crate::layer::binders::Repaint {
                use $crate::layer::binders::{PaintPropertyBinderBase as _, Repaint};
                if true $(&& self.$field.holds(&paint.$field))+ {
                    return Repaint::Held;
                }
                // Without rows, the vertices don't say whose values they draw.
                let Some(features) = &self.features else {
                    return Repaint::Unsupported;
                };
                let mut next = Self::new(paint, tile.zoom);
                if false $(|| !next.$field.repopulates())+ {
                    return Repaint::Unsupported;
                }
                $crate::draw::rows::pad_rows(&mut next.interleaved_vertex_buffer);
                let positions = $crate::text::atlas::ImagePositions::default();
                for (index, length, section) in features.calls() {
                    let Ok(feature) = tile.layer.feature(index) else {
                        return Repaint::Unsupported;
                    };
                    next.populate(&$crate::layer::binders::PopulateContext {
                        feature: &feature, length, index, pattern_positions: &positions, pattern_dependencies: None,
                        canonical: tile.canonical, world: tile.world, formatted_section: section,
                    });
                }
                if let Some(states) = tile.states
                    && next.depends_on_feature_state()
                {
                    next.feature_state(states, tile.layer);
                }
                *self = next;
                Repaint::Wrote
            }
        }

        impl $name {
            /// The properties of `evaluated` that a program reads from
            /// uniforms where every data-driven one has values per vertex,
            /// as [`paint`](Self::paint) finds them of a bucket with
            /// features: the constant ones. What a layer's shaders read,
            /// as far as its values tell before it has tiles.
            pub(crate) fn uniforms(evaluated: &$props) -> $crate::draw::Uniforms {
                let mut uniforms = $crate::draw::Uniforms::default();
                $(if evaluated.$field.is_constant() {
                    $(uniforms.insert($attribute);)+
                })+
                uniforms
            }

            /// How a program reads the values of `evaluated`'s data-driven
            /// properties in `vertices`, the vertices of the paint values,
            /// and which of the properties it reads from uniforms.
            pub(crate) fn paint(
                &self,
                evaluated: &$props,
                vertices: Option<&$crate::draw::VertexBuffer>,
            ) -> $crate::layer::binders::PaintAttributes {
                let mut read = Vec::new();
                let mut uniforms = $crate::draw::Uniforms::default();
                $($crate::layer::binders::bind_paint_property(
                    &self.$field,
                    &self.interleaved_vertex_buffer,
                    &[$($attribute),+],
                    evaluated.$field.is_constant(),
                    &mut read,
                    &mut uniforms,
                );)+
                $crate::layer::binders::paint_attributes(&self.interleaved_vertex_buffer, vertices, read, uniforms)
            }

            /// Uploads or reuses the paint vertex buffer for `geometry` and
            /// returns its bound [`PaintAttributes`].
            pub(crate) fn bind_paint(
                &self,
                res: &mut $crate::draw::Resources<'_>,
                geometry: &$crate::layer::BucketGeometry,
                evaluated: &$props,
            ) -> $crate::layer::binders::PaintAttributes {
                let paint = $crate::layer::paint_vertices(
                    res,
                    geometry,
                    &self.interleaved_vertex_buffer,
                    $crate::layer::binders::PaintBinders::depends_on_feature_state(self),
                );
                self.paint(evaluated, paint.as_ref())
            }
        }
    };
}

/// The images of a feature's pattern at the zooms its cross-fade reads: a
/// pattern property's dependency, which its binder takes the positions of.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PatternDependency {
    pub min: String,
    pub mid: String,
    pub max: String,
}

/// Each layer's [`PatternDependency`] of a feature, by layer id.
pub type PatternLayerMap = HashMap<String, PatternDependency>;
