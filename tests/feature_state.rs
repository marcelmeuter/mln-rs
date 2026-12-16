//! The feature state that a map keeps, and its way to the frames and the
//! rendered queries.

use mln_rs::mln_engine::geo::ScreenCoordinate;
use mln_rs::mln_engine::map::MapMode;
use mln_rs::mln_style::feature::{Identifier, Value};
use mln_rs::mln_style::size::Size;
use mln_rs::{
    DemandMode, FeatureState, FeatureStateSelector, FrameDisposition, RenderedQueryGeometry, RenderedQueryOptions,
};

use crate::support::{StillMap, StillOptions, center_pixel};

const SIZE: Size = Size { width: 64, height: 64 };
const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];

/// Point 1 off to the east, and point 2 at the center, green while selected
/// and red otherwise.
const POINTS_STYLE: &str = r##"{"version":8,"transition":{"duration":0},"sources":{"points":{"type":"geojson","data":{"type":"FeatureCollection","features":[{"type":"Feature","id":1,"properties":{},"geometry":{"type":"Point","coordinates":[30,0]}},{"type":"Feature","id":2,"properties":{},"geometry":{"type":"Point","coordinates":[0,0]}}]}}},"layers":[{"id":"points","type":"circle","source":"points","paint":{"circle-radius":20,"circle-color":["case",["boolean",["feature-state","selected"],false],"#00ff00","#ff0000"]}}]}"##;

fn point(id: u64) -> FeatureStateSelector {
    FeatureStateSelector::feature("points", Identifier::Uint(id))
}

fn selected() -> FeatureState {
    FeatureState::from_iter([("selected".to_owned(), Value::Bool(true))])
}

fn continuous_map() -> StillMap {
    StillMap::new(StillOptions { size: SIZE, mode: MapMode::Continuous, ..StillOptions::default() })
}

/// Renders one frame, whether or not the map changed.
fn render(map: &mut StillMap) {
    let result = map.frame_with(DemandMode::Force);
    assert_eq!(FrameDisposition::Rendered, result.disposition);
}

/// The state of the features drawn at the center in the map's last frame.
fn center_states(map: &mut StillMap) -> Vec<FeatureState> {
    let center = RenderedQueryGeometry::Point(ScreenCoordinate::new(32.0, 32.0));
    let features = map.query(&center, &RenderedQueryOptions::default());
    features.into_iter().map(|feature| feature.state).collect()
}

#[test]
fn a_frame_shows_and_queries_the_state_of_the_update_it_renders() {
    let mut map = continuous_map();
    map.load_json(POINTS_STYLE);
    // Set before the source first renders.
    map.map.set_feature_state(&point(1), selected()).unwrap();
    map.settle_forced();
    assert_eq!(RED, center_pixel(&map.image()));
    assert_eq!(vec![FeatureState::new()], center_states(&mut map));

    // The state moves to the center point. A rendered query reads the last
    // frame, so it sees the move once a frame renders it.
    map.map.remove_feature_state(&point(1)).unwrap();
    map.map.set_feature_state(&point(2), selected()).unwrap();
    assert_eq!(vec![FeatureState::new()], center_states(&mut map));
    render(&mut map);
    assert_eq!(GREEN, center_pixel(&map.image()));
    assert_eq!(vec![selected()], center_states(&mut map));

    // A command group holds the update, and the state with it.
    map.map.begin_command_group();
    map.map.remove_feature_state(&point(2)).unwrap();
    render(&mut map);
    assert_eq!(GREEN, center_pixel(&map.image()));
    map.map.end_command_group().unwrap();
    render(&mut map);
    assert_eq!(RED, center_pixel(&map.image()));
    assert_eq!(vec![FeatureState::new()], center_states(&mut map));

    // Renderer data cleared takes the state with it, and the next frame
    // gives it again.
    map.map.set_feature_state(&point(2), selected()).unwrap();
    render(&mut map);
    map.map.clear_data();
    map.settle_forced();
    assert_eq!(GREEN, center_pixel(&map.image()));
}

#[test]
fn a_kept_source_loses_the_state_of_a_removed_one() {
    let mut map = continuous_map();
    map.load_json(POINTS_STYLE);
    map.map.set_feature_state(&point(2), selected()).unwrap();
    map.settle_forced();
    assert_eq!(GREEN, center_pixel(&map.image()));

    // No frame renders between the removal and the new source, so the
    // renderer keeps the source that it drew under the ID.
    let style: serde_json::Value = serde_json::from_str(POINTS_STYLE).unwrap();
    map.map.remove_style_layer("points").unwrap();
    map.map.remove_style_source("points").unwrap();
    map.map.add_style_source_json("points", &style["sources"]["points"].to_string()).unwrap();
    map.map.add_style_layer_json(&style["layers"][0].to_string(), None).unwrap();
    map.settle_forced();
    assert_eq!(RED, center_pixel(&map.image()));

    // So does a style load.
    map.map.set_feature_state(&point(2), selected()).unwrap();
    render(&mut map);
    assert_eq!(GREEN, center_pixel(&map.image()));
    map.load_json(POINTS_STYLE);
    map.settle_forced();
    assert_eq!(RED, center_pixel(&map.image()));
}
