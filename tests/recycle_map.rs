//! A map that loads one style after another draws each as a map that loaded
//! only that style does: nothing of the style before stays.

use mln_rs::mln_style::bitmap::PremultipliedImage;
use mln_rs::mln_style::size::Size;
use serde_json::json;

use crate::support::StillMap;

/// Loads into `map` an empty style, then adds to it the style image `marker`
/// of 16 px a side, all `rgba`, and a point at the center that shows it.
fn load_style(map: &mut StillMap, rgba: [u8; 4]) {
    map.load_json(r#"{"version": 8, "sources": {}, "layers": []}"#);
    let source = json!({"type": "geojson", "data": {"type": "Point", "coordinates": [0, 0]}});
    map.map.add_style_source_json("point", &source.to_string()).unwrap();
    let layer = json!({"id": "marker", "type": "symbol", "source": "point", "layout": {"icon-image": "marker"}});
    map.map.add_style_layer_json(&layer.to_string(), None).unwrap();
    let image = PremultipliedImage::from_vec(Size::new(16, 16), rgba.repeat(16 * 16));
    let image = mln_style::image::StyleImage::new(
        "marker".to_owned(),
        image,
        1.0,
        false,
        Vec::new(),
        Vec::new(),
        None,
        None,
        None,
    );
    map.map.set_style_image(image.expect("a style image")).unwrap();
}

/// The still image of a fresh map that loaded the style of `rgba`'s marker.
fn fresh(rgba: [u8; 4]) -> PremultipliedImage {
    let mut map = StillMap::still();
    load_style(&mut map, rgba);
    map.render()
}

/// Each style of a map that loads a red marker's, then a blue one's under
/// the same ids, draws as a fresh map of that style: the second draws its own
/// marker, not the first style's.
#[test]
fn each_style_of_a_recycled_map_draws_as_a_fresh_map_of_it() {
    let (red, blue) = ([255, 0, 0, 255], [0, 0, 255, 255]);
    let mut map = StillMap::still();
    load_style(&mut map, red);
    let first = map.render();
    assert!(first == fresh(red), "the first style draws otherwise than a fresh map of it");
    load_style(&mut map, blue);
    let second = map.render();
    assert!(second != first, "the second style draws the first style's marker");
    assert!(second == fresh(blue), "the second style draws otherwise than a fresh map of it");
}
