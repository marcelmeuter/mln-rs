//! The roofs that slope down to the eaves on every side, hipped and
//! mansard: over the polygon's straight skeleton, where each edge's slope
//! rises until it meets the others'.

use geo_straight_skeleton::Skeleton;
use glam::DVec2;
use mln_style::geometry::Point;
use mln_style::types::FillExtrusionRoofShapeType;
use smallvec::SmallVec;

use super::planes::{MANSARD_BREAK, MANSARD_INSET};
use super::{Footprint, Surface, Work};
use crate::layers::tessellator::Tessellator;

/// The most vertices of a polygon whose skeleton is worked out, which takes
/// time by the square of them at worst.
const MAX_VERTICES: usize = 1024;

/// The least distance in tile units from the eaves to the top of a roof
/// that is worth its slopes.
const MIN_RUN: f64 = 1.0;

/// A slope of a roof's profile: from `from` of the way in from the eaves to
/// the top, where it is `fraction` of the way up, rising by `slope` to the
/// next.
struct Slope {
    from: f64,
    fraction: f64,
    slope: f64,
}

/// The profile of a roof of `shape` from the eaves in to the top.
fn profile(shape: FillExtrusionRoofShapeType) -> &'static [Slope] {
    const HIPPED: &[Slope] = &[Slope { from: 0.0, fraction: 0.0, slope: 1.0 }];
    const MANSARD: &[Slope] = &[
        Slope { from: 0.0, fraction: 0.0, slope: MANSARD_BREAK / MANSARD_INSET },
        Slope { from: MANSARD_INSET, fraction: MANSARD_BREAK, slope: (1.0 - MANSARD_BREAK) / (1.0 - MANSARD_INSET) },
    ];
    if shape == FillExtrusionRoofShapeType::Mansard { MANSARD } else { HIPPED }
}

/// Where the edge from `a` to `b`, each a point and how far in from the
/// eaves it is, is `level` in. The same point for the edge given from
/// either end, so that the faces on either side of it share it.
fn level_crossing(a: (DVec2, f64), b: (DVec2, f64), level: f64) -> DVec2 {
    let (low, high) = if (a.0.x, a.0.y) <= (b.0.x, b.0.y) { (a, b) } else { (b, a) };
    let span = high.1 - low.1;
    if span == 0.0 {
        return low.0.midpoint(high.0);
    }
    low.0 + (high.0 - low.0) * ((level - low.1) / span).clamp(0.0, 1.0)
}

/// The corners of a piece of a skeleton's face, each with how far in from
/// the eaves it is.
type Corners = SmallVec<[(DVec2, f64); 8]>;

/// The part of the convex polygon `points`, each with how far in from the
/// eaves it is, that is between `from` and `to` in.
fn band(points: &[(DVec2, f64)], from: f64, to: f64) -> Corners {
    let cut = |points: &[(DVec2, f64)], level: f64, above: bool| {
        let inside = |depth: f64| if above { depth >= level } else { depth <= level };
        let mut kept = Corners::new();
        let Some(&last) = points.last() else { return kept };
        let mut previous = last;
        for &point in points {
            if (previous.1 < level && point.1 > level) || (previous.1 > level && point.1 < level) {
                kept.push((level_crossing(previous, point, level), level));
            }
            if inside(point.1) {
                kept.push(point);
            }
            previous = point;
        }
        kept
    };
    cut(&cut(points, from, true), to, false)
}

/// Builds the roof of `shape` over `footprint`'s straight skeleton into
/// `surface`. `false` for a polygon without one, such as one that crosses
/// itself, and for one too narrow or with too many vertices.
pub(super) fn build(
    footprint: &Footprint<'_>,
    shape: FillExtrusionRoofShapeType,
    surface: &mut Surface<'_>,
    work: &mut Work,
    tessellator: &mut Tessellator,
) -> bool {
    if footprint.points.len() > MAX_VERTICES {
        return false;
    }
    work.skeleton_rings.resize_with(footprint.ring_ends.len(), Vec::new);
    for (ring, points) in work.skeleton_rings.iter_mut().zip(footprint.rings()) {
        ring.clear();
        ring.extend(points.iter().map(|p| [p.x, p.y]));
    }
    let Ok(skeleton) = Skeleton::build(&work.skeleton_rings) else { return false };
    // How far in from the eaves the skeleton's top is.
    let run = skeleton.vertices.iter().map(|vertex| vertex[2]).fold(0.0, f64::max);
    if !run.is_finite() || run < MIN_RUN {
        return false;
    }
    let slopes = profile(shape);

    // A face is what one edge's slope covers: how far in a point of it is,
    // is how far it is from the edge.
    for face in &skeleton.faces {
        let corners: Option<Corners> = face
            .vertices
            .iter()
            .map(|&i| skeleton.vertices.get(i).map(|&[x, y, depth]| (DVec2::new(x, y), depth / run)))
            .collect();
        let Some(corners) = corners else { return false };
        let (Some(&[x0, y0, _]), Some(&[x1, y1, _])) =
            (skeleton.vertices.get(face.edge.0), skeleton.vertices.get(face.edge.1))
        else {
            return false;
        };
        let Some(along) = (DVec2::new(x1, y1) - DVec2::new(x0, y0)).try_normalize() else { continue };
        if corners.len() < 3 {
            continue;
        }
        // Into the face from its edge, which the face's farthest vertex is
        // on the side of.
        let inward = along.perp();
        let farthest = corners.iter().map(|&(p, _)| (p - DVec2::new(x0, y0)).dot(inward));
        let inward = if farthest.fold(0.0, |far: f64, d| if d.abs() > far.abs() { d } else { far }) < 0.0 {
            -inward
        } else {
            inward
        };

        work.tessellated.clear();
        work.tessellated.extend(corners.iter().map(|&(p, _)| Point::new(p.x, p.y)));
        work.triangulate(&[corners.len()], tessellator);
        for (i, slope) in slopes.iter().enumerate() {
            let to = slopes.get(i + 1).map_or(f64::INFINITY, |next| next.from);
            let gradient = inward * (slope.slope / run);
            surface.start_face();
            for triangle in &work.triangles {
                let triangle = triangle.map(|i| corners[i as usize]);
                let mut piece =
                    if slopes.len() == 1 { Corners::from_slice(&triangle) } else { band(&triangle, slope.from, to) };
                for (_, depth) in &mut piece {
                    *depth = slope.fraction + (*depth - slope.from) * slope.slope;
                }
                surface.polygon(&piece, gradient);
            }
        }
    }
    surface.roof.level_outline(footprint.polygon);
    surface.roof.run = run;
    true
}
