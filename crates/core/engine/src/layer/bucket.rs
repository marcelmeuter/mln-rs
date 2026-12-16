//! Buckets: what a tile's layout makes of a layer group's features for the
//! layers' draws, their vertices, indices and paint values. Workers build
//! buckets and send them to the render thread, which owns each one once, in
//! its tile's contents, as a `Stored` bucket behind `dyn ErasedBucket`.
//! A layer type's `Bucket` names its data to an `Upload`; the engine
//! keeps the rest: the bucket's identity, whether it uploaded, and the
//! feature-state rewrites of its paint values.

use std::any::Any;

use mln_gfx::gpu::Caps;
use mln_wire::{Wire, Writer};

use crate::draw::context::Context;
use crate::draw::identity::SimpleIdentity;
use crate::draw::resources::Resources;
use crate::draw::rows::reads_row_buffer;
use crate::layer::bucket_geometry::{BucketGeometry, GeometryUpload, GeometryVec};
use crate::layer::dynamic::DynamicBucket;
use crate::layer::paint_property_binder::{LayerBinders, PaintBinders, Repaint, RepaintTile};
use crate::tile::TileLayer;

/// The state of each feature of a source layer, by the feature's id.
pub type FeatureStates = mln_style::hash::HashMap<String, mln_style::feature::FeatureState>;
/// The state of each feature of each source layer, by source layer and
/// feature id.
pub type LayerFeatureStates = mln_style::hash::HashMap<String, FeatureStates>;

/// What a layout makes of a tile for a group of layers: the vertices,
/// indices and paint values that their draws read.
///
/// The engine moves a bucket from the worker to the render thread and uploads
/// it.
pub trait Bucket: Clone + Send + Wire + 'static {
    /// Names the bucket's `GeometryVec`s and `LayerBinders` to `up`: the
    /// engine moves them into the context's stores once the bucket reaches
    /// the render thread, and rewrites the binders' values where feature
    /// state changes.
    fn upload(&mut self, up: &mut Upload<'_>);

    /// How far above the ground, in meters, the bucket's highest content
    /// is raised, for a layer whose content's elevation is an expression.
    fn max_elevation(&self) -> f32 {
        0.0
    }

    /// How far below the ground, in meters (0 or negative), the bucket's
    /// lowest data-driven content reaches for `layer_id`.
    fn min_elevation(&self, _layer_id: &str) -> f32 {
        0.0
    }
}

/// What a bucket names its data to, in its [`upload`](Bucket::upload).
pub struct Upload<'a> {
    kind: Kind<'a>,
}

enum Kind<'a> {
    /// Moves the data into the context's stores.
    Geometry(GeometryUpload<'a>),
    /// Rewrites the binders of the layer `layer_id` for `states`, the
    /// states of `layer`'s features, and records whether any read them.
    FeatureState { states: &'a FeatureStates, layer: &'a TileLayer<'a>, layer_id: &'a str, rewrote: bool },
    /// Mixes the transitions of the binders of the layer `layer_id` for
    /// `paint`, its evaluated paint values this frame, and records whether
    /// any wrote values, and whether any hasn't ended.
    Transition { layer_id: &'a str, paint: &'a dyn Any, mixed: bool, pending: bool },
    /// Brings the binders of the layer `layer_id` to `paint`, its evaluated
    /// paint values now, from `tile`'s data
    /// ([`PaintBinders::repaint`]): records what they did, `None` where the
    /// bucket has none of the layer's, and the keys of the values they
    /// replaced.
    Repaint {
        layer_id: &'a str,
        paint: &'a dyn Any,
        tile: &'a RepaintTile<'a>,
        outcome: Option<Repaint>,
        replaced: Vec<SimpleIdentity>,
    },
}

impl<'a> Upload<'a> {
    /// The upload of a bucket whose geometry `geometry` keeps, through `res`:
    /// what the engine makes as a bucket reaches the render thread, for a
    /// type's tests of its buckets.
    pub fn geometry(geometry: &'a mut BucketGeometry, res: &'a mut Resources<'_>) -> Self {
        Upload { kind: Kind::Geometry(GeometryUpload::new(geometry, res.context)) }
    }
}

impl Upload<'_> {
    /// What the context's device allows, where the upload moves data: a
    /// bucket names only the vectors its draws read there. `None` where the
    /// upload rewrites the binders' values that read feature state, and
    /// moves nothing.
    #[must_use]
    pub fn caps(&self) -> Option<&Caps> {
        match &self.kind {
            Kind::Geometry(geometry) => Some(geometry.caps()),
            Kind::FeatureState { .. } | Kind::Transition { .. } | Kind::Repaint { .. } => None,
        }
    }

    /// Names `vec`, vertices that the bucket's draws read
    /// ([`bucket_vertices`](crate::layer::bucket_geometry::bucket_vertices)).
    pub fn vec<V: bytemuck::Pod>(&mut self, vec: &mut GeometryVec<V>) {
        if let Kind::Geometry(geometry) = &mut self.kind {
            geometry.move_vertices(vec);
        }
    }

    /// Names `indexes`, which the bucket's draws draw
    /// ([`bucket_indexes`](crate::layer::bucket_geometry::bucket_indexes)).
    pub fn indexes(&mut self, indexes: &mut GeometryVec<u16>) {
        if let Kind::Geometry(geometry) = &mut self.kind {
            geometry.move_indexes(indexes);
        }
    }

    /// Keeps the vertices that `make` makes of the data of `vec`, for
    /// [`derived_vertices`](crate::layer::bucket_geometry::derived_vertices).
    /// Before `vec` is named.
    pub fn derive<V: bytemuck::Pod, D: bytemuck::Pod>(
        &mut self,
        vec: &GeometryVec<V>,
        make: impl FnOnce(&[V]) -> Vec<D>,
    ) {
        if let Kind::Geometry(geometry) = &mut self.kind {
            geometry.derive_vertices(vec, make);
        }
    }

    /// Names `binders`, whose values the bucket's draws read
    /// ([`paint_vertices`](crate::layer::bucket_geometry::paint_vertices)).
    /// Values that feature state rewrites stay with the bucket.
    pub fn binders<P: PaintBinders>(&mut self, binders: &mut LayerBinders<P>) {
        for (layer_id, binders) in binders.iter_mut() {
            self.paint(layer_id, binders);
        }
    }

    /// Names `binders`, the layer `layer_id`'s, whose values are feature
    /// rows ([`crate::draw::rows`]), as [`paint`](Self::paint) names them.
    /// On a device that reads rows from a texture, the upload moves them
    /// into one, which the bucket's draws share.
    pub fn rows<P: PaintBinders>(&mut self, layer_id: &str, binders: &mut P) {
        if let Kind::Geometry(geometry) = &mut self.kind
            && !reads_row_buffer(geometry.caps())
        {
            let depends_on_feature_state = binders.depends_on_feature_state();
            geometry.move_rows(binders.vertices_mut(), depends_on_feature_state);
        } else {
            self.paint(layer_id, binders);
        }
    }

    /// Names `binders`, the layer `layer_id`'s, as [`binders`](Self::binders)
    /// names each layer's, for a bucket that keeps a layer's binders its own
    /// way.
    pub fn paint<P: PaintBinders>(&mut self, layer_id: &str, binders: &mut P) {
        match &mut self.kind {
            Kind::Geometry(geometry) => {
                let depends_on_feature_state = binders.depends_on_feature_state();
                geometry.move_paint(binders.vertices_mut(), depends_on_feature_state);
            }
            Kind::FeatureState { states, layer, layer_id: changed, rewrote } => {
                if layer_id == *changed && binders.depends_on_feature_state() {
                    binders.feature_state(states, layer);
                    *rewrote = true;
                }
            }
            Kind::Transition { layer_id: stepped, paint, mixed, pending } => {
                if layer_id == *stepped
                    && let Some(paint) = paint.downcast_ref::<P::Paint>()
                {
                    *mixed |= binders.step_transition(paint);
                    *pending |= binders.transition_pending();
                }
            }
            Kind::Repaint { layer_id: repainted, paint, tile, outcome, replaced } => {
                if layer_id != *repainted {
                    return;
                }
                let Some(paint) = paint.downcast_ref::<P::Paint>() else {
                    *outcome = Some(Repaint::Unsupported);
                    return;
                };
                let key = binders.vertices_mut().shared_vertex_vector.key();
                let repaint = binders.repaint(paint, tile);
                if repaint == Repaint::Wrote {
                    replaced.push(key);
                }
                *outcome = Some(outcome.map_or(repaint, |outcome| outcome.and(repaint)));
            }
        }
    }
}

/// A bucket with what the engine keeps of it: its identity, which tells
/// apart what the tile's layers made of it, and whether its data is in its
/// tile's stores as it is. A copy keeps the identity: its draws are the
/// same. The worker codec writes the bucket alone, so a bucket read from a
/// worker is new to the side that reads it.
#[derive(Clone)]
pub(crate) struct Stored<B> {
    pub(crate) bucket: B,
    id: SimpleIdentity,
    uploaded: bool,
    /// The keys of the values a repaint replaced, which the next upload
    /// lets go of in the tile's stores.
    replaced: Vec<SimpleIdentity>,
}

impl<B> Stored<B> {
    pub(crate) fn new(bucket: B) -> Self {
        Stored { bucket, id: SimpleIdentity::new(), uploaded: false, replaced: Vec::new() }
    }
}

/// Wraps a typed [`Bucket`] into a boxed [`ErasedBucket`] with a fresh
/// [`SimpleIdentity`].
#[must_use]
pub fn erase<B: Bucket>(bucket: B) -> Box<dyn ErasedBucket> {
    Box::new(Stored::new(bucket))
}

/// The dynamic layer bucket that `bucket` is, if it is one.
pub(crate) fn dynamic_bucket(bucket: &dyn ErasedBucket) -> Option<&DynamicBucket> {
    let bucket: &dyn Any = bucket;
    bucket.downcast_ref::<Stored<DynamicBucket>>().map(|stored| &stored.bucket)
}

/// The dynamic layer bucket that `bucket` is, if it is one.
pub(crate) fn dynamic_bucket_mut(bucket: &mut dyn ErasedBucket) -> Option<&mut DynamicBucket> {
    let bucket: &mut dyn Any = bucket;
    bucket.downcast_mut::<Stored<DynamicBucket>>().map(|stored| &mut stored.bucket)
}

/// What the engine does with a bucket, whatever its type.
pub trait ErasedBucket: Any + Send {
    /// The bucket's identity.
    fn id(&self) -> SimpleIdentity;

    /// Whether the bucket has data its tile's stores don't have yet.
    fn needs_upload(&self) -> bool;

    /// Moves the bucket's data into `geometry`'s stores in `context`.
    fn upload(&mut self, geometry: &mut BucketGeometry, context: &mut Context);

    /// Rewrites the values of the layer `layer_id` that read feature state
    /// for `states`, the states of `layer`'s features. Returns whether the
    /// bucket has any.
    fn set_feature_state(&mut self, states: &FeatureStates, layer: &TileLayer<'_>, layer_id: &str) -> bool;

    /// Mixes the transitions of the values of the layer `layer_id` for
    /// `paint`, its evaluated paint values this frame
    /// ([`PaintBinders::step_transition`](crate::layer::binders::PaintBinders::step_transition)).
    /// Returns whether it wrote any, and whether any hasn't ended.
    fn step_transition(&mut self, layer_id: &str, paint: &dyn Any) -> (bool, bool);

    /// Brings the values of the layer `layer_id` to `paint`, its evaluated
    /// paint values now, from `tile`'s data, without laying the tile out
    /// again ([`PaintBinders::repaint`]). A bucket whose values changed is
    /// another bucket to the draws, and uploads again.
    fn repaint(&mut self, layer_id: &str, paint: &dyn Any, tile: &RepaintTile<'_>) -> Repaint;

    /// [`Bucket::max_elevation`].
    fn max_elevation(&self) -> f32;

    /// [`Bucket::min_elevation`].
    fn min_elevation(&self, layer_id: &str) -> f32;

    /// Clones the bucket for benchmark fixture replay.
    #[cfg(feature = "bench")]
    fn clone_bucket(&self) -> Box<dyn ErasedBucket>;

    /// Writes the bucket for its layer type's
    /// `read_bucket`.
    fn write_wire(&self, w: &mut Writer<'_>);
}

impl<B: Bucket> ErasedBucket for Stored<B> {
    fn id(&self) -> SimpleIdentity {
        self.id
    }

    fn needs_upload(&self) -> bool {
        !self.uploaded
    }

    fn upload(&mut self, geometry: &mut BucketGeometry, context: &mut Context) {
        let mut geometry = GeometryUpload::new(geometry, context);
        for key in self.replaced.drain(..) {
            geometry.release(key);
        }
        self.bucket.upload(&mut Upload { kind: Kind::Geometry(geometry) });
        self.uploaded = true;
    }

    fn set_feature_state(&mut self, states: &FeatureStates, layer: &TileLayer<'_>, layer_id: &str) -> bool {
        let mut upload = Upload { kind: Kind::FeatureState { states, layer, layer_id, rewrote: false } };
        self.bucket.upload(&mut upload);
        matches!(upload.kind, Kind::FeatureState { rewrote: true, .. })
    }

    fn step_transition(&mut self, layer_id: &str, paint: &dyn Any) -> (bool, bool) {
        let mut upload = Upload { kind: Kind::Transition { layer_id, paint, mixed: false, pending: false } };
        self.bucket.upload(&mut upload);
        match upload.kind {
            Kind::Transition { mixed, pending, .. } => (mixed, pending),
            _ => (false, false),
        }
    }

    fn repaint(&mut self, layer_id: &str, paint: &dyn Any, tile: &RepaintTile<'_>) -> Repaint {
        let kind = Kind::Repaint { layer_id, paint, tile, outcome: None, replaced: Vec::new() };
        let mut upload = Upload { kind };
        self.bucket.upload(&mut upload);
        let Kind::Repaint { outcome, replaced, .. } = upload.kind else {
            return Repaint::Held;
        };
        // A bucket without binders of the layer has no values to write.
        let outcome = outcome.unwrap_or(Repaint::Held);
        if outcome == Repaint::Wrote {
            self.id = SimpleIdentity::new();
            self.uploaded = false;
            self.replaced.extend(replaced);
        }
        outcome
    }

    fn max_elevation(&self) -> f32 {
        self.bucket.max_elevation()
    }

    fn min_elevation(&self, layer_id: &str) -> f32 {
        self.bucket.min_elevation(layer_id)
    }

    #[cfg(feature = "bench")]
    fn clone_bucket(&self) -> Box<dyn ErasedBucket> {
        Box::new(self.clone())
    }

    fn write_wire(&self, w: &mut Writer<'_>) {
        self.bucket.write(w);
    }
}

impl dyn ErasedBucket {
    /// The bucket as a `B`; `None` for one of another type.
    pub(crate) fn downcast_ref<B: Bucket>(&self) -> Option<&B> {
        let any: &dyn Any = self;
        Some(&any.downcast_ref::<Stored<B>>()?.bucket)
    }
}
