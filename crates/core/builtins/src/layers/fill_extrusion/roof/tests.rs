use std::collections::{BTreeMap, BTreeSet};

use glam::DVec2;
use mln_style::geometry::Point;
use mln_style::types::FillExtrusionRoofShapeType::{
    self, Dome, Gabled, Gambrel, HalfHipped, Hipped, Mansard, Pyramidal, Round, Saltbox, Skillion,
};
use rstest::rstest;

use super::{Roof, build};
use crate::layers::tessellator::Tessellator;

const PITCHED: [FillExtrusionRoofShapeType; 10] =
    [Skillion, Gabled, Hipped, HalfHipped, Pyramidal, Mansard, Gambrel, Saltbox, Round, Dome];

fn ring(points: &[(i16, i16)]) -> Vec<Point<i16>> {
    let mut ring: Vec<Point<i16>> = points.iter().map(|&(x, y)| Point::new(x, y)).collect();
    ring.extend(ring.first().copied());
    ring
}

fn rectangle(x: i16, y: i16, width: i16, depth: i16) -> Vec<Point<i16>> {
    ring(&[(x, y), (x + width, y), (x + width, y + depth), (x, y + depth)])
}

fn l_shape() -> Vec<Point<i16>> {
    ring(&[(100, 100), (300, 100), (300, 180), (180, 180), (180, 300), (100, 300)])
}

fn roof(polygon: &[Vec<Point<i16>>], shape: FillExtrusionRoofShapeType, facing: Option<DVec2>) -> Option<Roof> {
    build(polygon, shape, facing, &mut Tessellator::default()).cloned()
}

/// The vertices of `roof`'s outline, each with how far up the roof its wall
/// rises.
fn outline(roof: &Roof) -> Vec<Vec<(Point<i16>, f32)>> {
    roof.rings().map(|(ring, rises)| ring.iter().copied().zip(rises.iter().copied()).collect()).collect()
}

/// The area of `roof`'s surface as seen from above.
fn area(roof: &Roof) -> f64 {
    let at = |i: u32| {
        let p = roof.vertices[i as usize].at;
        DVec2::new(f64::from(p.x), f64::from(p.y))
    };
    roof.triangles.iter().map(|&[a, b, c]| (at(b) - at(a)).perp_dot(at(c) - at(a)).abs() / 2.0).sum()
}

/// Checks that `roof` closes the top of its polygon's walls: every edge of
/// its surface is shared by two of its triangles at the same heights, or by
/// one and the top of a wall, which the outline has. A triangle that stands
/// upright, which the surface has facing both ways, counts once.
fn assert_closed(roof: &Roof, label: &str) {
    type Corner = (i16, i16, i32);
    let corner = |at: Point<i16>, fraction: f32| -> Corner { (at.x, at.y, (fraction * 4096.0).round() as i32) };
    let mut edges: BTreeMap<(Corner, Corner), u32> = BTreeMap::new();
    let mut add = |a: Corner, b: Corner| {
        if a != b {
            *edges.entry((a.min(b), a.max(b))).or_default() += 1;
        }
    };
    let mut triangles = BTreeSet::new();
    for triangle in &roof.triangles {
        let mut corners = triangle.map(|i| {
            let vertex = roof.vertices[i as usize];
            corner(vertex.at, vertex.fraction)
        });
        corners.sort_unstable();
        if triangles.insert(corners) {
            for i in 0..3 {
                add(corners[i], corners[(i + 1) % 3]);
            }
        }
    }
    for ring in outline(roof) {
        for edge in ring.windows(2) {
            add(corner(edge[0].0, edge[0].1), corner(edge[1].0, edge[1].1));
        }
    }
    let open: Vec<_> = edges.into_iter().filter(|&(_, count)| count % 2 != 0).collect();
    assert!(open.is_empty(), "{label}: {} open edges, such as {:?}", open.len(), &open[..open.len().min(4)]);
}

#[rstest]
fn a_roof_closes_the_top_of_its_walls(
    #[values(Skillion, Gabled, Hipped, HalfHipped, Pyramidal, Mansard, Gambrel, Saltbox, Round, Dome)]
    shape: FillExtrusionRoofShapeType,
    #[values("rectangle", "odd rectangle", "l shape", "courtyard", "turned", "octagon", "small", "tiny")] polygon: &str,
) {
    let rings = match polygon {
        "rectangle" => vec![rectangle(100, 100, 200, 120)],
        // Its ridge and its center are on half units.
        "odd rectangle" => vec![rectangle(7, 11, 201, 101)],
        "l shape" => vec![l_shape()],
        "courtyard" => vec![rectangle(100, 100, 300, 300), {
            let mut hole = rectangle(200, 200, 100, 100);
            hole.reverse();
            hole
        }],
        "turned" => vec![ring(&[(100, 40), (260, 160), (200, 240), (40, 120)])],
        // Their steepest faces are narrower than a tile unit.
        "small" => vec![rectangle(100, 100, 20, 20)],
        "tiny" => vec![ring(&[(100, 100), (109, 101), (108, 108), (101, 107)])],
        _ => vec![ring(&[(60, 0), (140, 0), (200, 60), (200, 140), (140, 200), (60, 200), (0, 140), (0, 60)])],
    };
    let label = format!("{shape:?} over {polygon}");
    let roof = roof(&rings, shape, None).unwrap_or_else(|| panic!("{label}: no roof"));
    assert_closed(&roof, &label);
    // It covers the polygon and no more.
    let ring_area = |ring: &Vec<Point<i16>>| {
        let sum: i64 = ring
            .windows(2)
            .map(|e| i64::from(e[0].x) * i64::from(e[1].y) - i64::from(e[1].x) * i64::from(e[0].y))
            .sum();
        sum.abs() as f64 / 2.0
    };
    let polygon_area = ring_area(&rings[0]) - rings[1..].iter().map(ring_area).sum::<f64>();
    // Up to the whole tile units its vertices are on.
    let allowed = 0.02 * polygon_area + 4.0;
    assert!((area(&roof) - polygon_area).abs() <= allowed, "{label}: covers {} of {polygon_area}", area(&roof));
    assert!(roof.vertices.iter().all(|v| (0.0..=1.0).contains(&v.fraction) && v.gradient.is_finite()), "{label}");
    assert!(roof.vertices.iter().any(|v| v.fraction > 0.99), "{label}: no top");
    assert!(roof.run > 0.0);
}

#[test]
fn copies_of_a_polygon_in_two_tiles_have_the_same_roof() {
    for shape in PITCHED {
        let here = roof(&[l_shape()], shape, None).expect("a roof");
        let moved: Vec<Point<i16>> = l_shape().iter().map(|p| Point::new(p.x - 8192, p.y + 4096)).collect();
        let there = roof(&[moved], shape, None).expect("a roof");
        assert_eq!(here.triangles, there.triangles, "{shape:?}");
        assert_eq!(here.run, there.run, "{shape:?}");
        assert_eq!(here.vertices.len(), there.vertices.len(), "{shape:?}");
        for (a, b) in here.vertices.iter().zip(&there.vertices) {
            assert_eq!((a.at.x - 8192, a.at.y + 4096), (b.at.x, b.at.y), "{shape:?}");
            assert_eq!((a.fraction, a.gradient), (b.fraction, b.gradient), "{shape:?}");
        }
    }
}

#[test]
fn a_polygon_no_roof_can_be_laid_out_over_is_flat() {
    for shape in PITCHED {
        assert_eq!(roof(&[], shape, None), None, "{shape:?} over nothing");
        assert_eq!(roof(&[Vec::new()], shape, None), None, "{shape:?} over an empty ring");
        assert_eq!(roof(&[ring(&[(0, 0), (10, 0)])], shape, None), None, "{shape:?} over a line");
        assert_eq!(roof(&[ring(&[(0, 0), (50, 0), (100, 0)])], shape, None), None, "{shape:?} over a flat ring");
    }
}

#[test]
fn a_polygon_that_crosses_itself_or_has_no_width_still_has_a_roof_or_none() {
    let polygons: [Vec<Vec<Point<i16>>>; 5] = [
        vec![ring(&[(0, 0), (100, 100), (100, 0), (0, 100)])],
        vec![ring(&[(0, 0), (200, 0), (200, 200), (0, 0), (10, 50), (50, 10)])],
        vec![rectangle(10, 10, 1, 1)],
        vec![rectangle(-30000, -30000, 500, 1)],
        vec![rectangle(i16::MIN, i16::MIN, i16::MAX, i16::MAX), rectangle(0, 0, 5, 5)],
    ];
    for polygon in &polygons {
        for shape in PITCHED {
            for facing in [None, Some(DVec2::X), Some(DVec2::new(0.6, -0.8))] {
                if let Some(roof) = roof(polygon, shape, facing) {
                    assert!(roof.triangles.iter().flatten().all(|&i| (i as usize) < roof.vertices.len()));
                    assert!(roof.vertices.iter().all(|v| v.fraction.is_finite() && v.gradient.is_finite()));
                }
            }
        }
    }
}
