//! What the layers' tests share: resources over a GPU to upload to, and
//! features and geometries to lay out.

use std::borrow::Cow;

use mln_style::feature::{GeometryCollection, GeometryCoordinates, GeometryTileFeature, PropertyMap, ValueRef};
use mln_style::geometry::{FeatureType, Point};

/// Runs `f` with resources over a fake GPU, which it then tears down.
pub(crate) fn with_resources(f: impl FnOnce(&mut mln_engine::draw::Resources<'_>)) {
    mln_engine::draw::Resources::with_test_resources(f);
}

/// The geometry of these rings or lines.
pub(crate) fn collection(rings: &[&[(i16, i16)]]) -> GeometryCollection {
    GeometryCollection::from(
        rings
            .iter()
            .map(|ring| ring.iter().map(|&(x, y)| Point::new(x, y)).collect::<GeometryCoordinates>())
            .collect::<Vec<_>>(),
    )
}

/// The closed ring of the rectangle from `(x0, y0)` to `(x1, y1)`.
pub(crate) fn square(x0: i16, y0: i16, x1: i16, y1: i16) -> GeometryCollection {
    collection(&[&[(x0, y0), (x1, y0), (x1, y1), (x0, y1), (x0, y0)]])
}

/// A feature of a type, properties and geometry.
pub(crate) struct TestFeature {
    pub(crate) kind: FeatureType,
    pub(crate) properties: PropertyMap,
    pub(crate) geometry: GeometryCollection,
}

impl TestFeature {
    /// A feature of `kind` without properties.
    pub(crate) fn new(kind: FeatureType, geometry: &GeometryCollection) -> Self {
        TestFeature { kind, properties: PropertyMap::new(), geometry: geometry.clone() }
    }
}

impl GeometryTileFeature for TestFeature {
    fn feature_type(&self) -> FeatureType {
        self.kind
    }

    fn value_ref(&self, key: &str) -> Option<ValueRef<'_>> {
        self.properties.get(key).map(ValueRef::from)
    }

    fn geometries(&self) -> Result<Cow<'_, GeometryCollection>, mln_style::error::Error> {
        Ok(Cow::Borrowed(&self.geometry))
    }
}
