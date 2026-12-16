//! Showcase: "Data-driven transitions".
//!
//! Switches real OpenFreeMap roads and buildings between constant and
//! data-driven paint values, which fade feature by feature instead of
//! jumping, colors and widths alike. Picking another option before a fade
//! ends starts the next fade from what shows.

use mln_engine::camera::{AnimationOptions, CameraOptions, CameraUpdate, CameraUpdateMode, GesturePhase};
use mln_style::geo::LatLng;
use serde_json::{Value, json};

use crate::lab::{Control, ControlValue, HostState, LabEffect, Probe, ProbeCx, ProbeMeta, SegmentOption};

const ROADS: &str = "dd-roads";
const BUILDINGS: &str = "dd-buildings";

pub(crate) struct DataDrivenProbe {
    pub(crate) roads: String,
    pub(crate) width: String,
    pub(crate) buildings: String,
    pub(crate) duration_ms: f64,
}

impl Default for DataDrivenProbe {
    fn default() -> Self {
        Self { roads: "plain".to_owned(), width: "even".to_owned(), buildings: "plain".to_owned(), duration_ms: 1000.0 }
    }
}

impl DataDrivenProbe {
    fn road_color(&self) -> Value {
        match self.roads.as_str() {
            "class" => json!([
                "match",
                ["get", "class"],
                ["motorway", "trunk"],
                "#e8590c",
                "primary",
                "#f59f00",
                "secondary",
                "#37b24d",
                "tertiary",
                "#1c7ed6",
                "minor",
                "#7048e8",
                "#adb5bd"
            ]),
            "surface" => json!(["match", ["get", "surface"], "unpaved", "#a0522d", "paved", "#343a40", "#ced4da"]),
            "brunnel" => json!(["match", ["get", "brunnel"], "bridge", "#d6336c", "tunnel", "#1098ad", "#ced4da"]),
            _ => json!("#7c8796"),
        }
    }

    fn road_width(&self) -> Value {
        let at = |z12: Value, z18: Value| json!(["interpolate", ["exponential", 1.5], ["zoom"], 12, z12, 18, z18]);
        match self.width.as_str() {
            "class" => at(
                json!(["match", ["get", "class"], ["motorway", "trunk", "primary"], 2, 1]),
                json!([
                    "match",
                    ["get", "class"],
                    ["motorway", "trunk", "primary"],
                    26,
                    ["secondary", "tertiary"],
                    16,
                    5
                ]),
            ),
            "minor" => at(
                json!(["match", ["get", "class"], ["minor", "service"], 2, 0.5]),
                json!(["match", ["get", "class"], ["minor", "service"], 22, 4]),
            ),
            _ => at(json!(1), json!(8)),
        }
    }

    fn building_color(&self) -> Value {
        match self.buildings.as_str() {
            "height" => json!([
                "interpolate",
                ["linear"],
                ["coalesce", ["get", "render_height"], 0],
                0,
                "#fff3bf",
                30,
                "#ffa94d",
                100,
                "#e8590c",
                300,
                "#862e9c"
            ]),
            "colour" => json!(["to-color", ["coalesce", ["get", "colour"], "#d0d4db"], "#d0d4db"]),
            _ => json!("#d0d4db"),
        }
    }

    fn transition(&self) -> Value {
        json!({ "duration": self.duration_ms.round(), "delay": 0 })
    }

    pub(crate) fn build_style_json(&self) -> String {
        let transition = self.transition();
        json!({
            "version": 8,
            "name": "OpenFreeMap · Data-driven transitions",
            "sources": {
                "openmaptiles": { "type": "vector", "url": "https://tiles.openfreemap.org/planet" }
            },
            "layers": [
                { "id": "bg", "type": "background", "paint": { "background-color": "#f4f5f7" } },
                {
                    "id": "water", "type": "fill", "source": "openmaptiles", "source-layer": "water",
                    "paint": { "fill-color": "#cfe2f3" }
                },
                {
                    "id": "parks", "type": "fill", "source": "openmaptiles", "source-layer": "park",
                    "paint": { "fill-color": "#dcecd8" }
                },
                {
                    "id": ROADS, "type": "line", "source": "openmaptiles", "source-layer": "transportation",
                    "layout": { "line-cap": "round", "line-join": "round" },
                    "paint": {
                        "line-width": self.road_width(),
                        "line-width-transition": transition,
                        "line-color": self.road_color(),
                        "line-color-transition": transition,
                    }
                },
                {
                    "id": BUILDINGS, "type": "fill-extrusion", "source": "openmaptiles", "source-layer": "building",
                    "minzoom": 14,
                    "paint": {
                        "fill-extrusion-color": self.building_color(),
                        "fill-extrusion-color-transition": transition,
                        "fill-extrusion-height": ["coalesce", ["get", "render_height"], 0],
                        "fill-extrusion-base": ["coalesce", ["get", "render_min_height"], 0],
                        "fill-extrusion-opacity": 0.9
                    }
                }
            ]
        })
        .to_string()
    }

    fn sync_transitions(&self, cx: &mut ProbeCx<'_>) {
        let transition = self.transition().to_string();
        cx.set_layer_property(ROADS, "line-color-transition", &transition);
        cx.set_layer_property(ROADS, "line-width-transition", &transition);
        cx.set_layer_property(BUILDINGS, "fill-extrusion-color-transition", &transition);
    }
}

impl Probe for DataDrivenProbe {
    fn meta(&self) -> ProbeMeta {
        ProbeMeta {
            id: "data-driven",
            title: "Data-driven transitions",
            icon: "palette",
            description: "Paint values that differ by feature fade instead of jumping.",
            needs_tap: false,
            owns_style: true,
        }
    }

    fn controls(&self, _host: &HostState) -> Vec<Control> {
        vec![
            Control::segmented(
                "roads",
                "Road color",
                &self.roads,
                vec![
                    SegmentOption::new("plain", "Plain"),
                    SegmentOption::new("class", "Class"),
                    SegmentOption::new("surface", "Surface"),
                    SegmentOption::new("brunnel", "Bridges"),
                ],
            ),
            Control::segmented(
                "width",
                "Road width",
                &self.width,
                vec![
                    SegmentOption::new("even", "Even"),
                    SegmentOption::new("class", "Major roads"),
                    SegmentOption::new("minor", "Side streets"),
                ],
            ),
            Control::segmented(
                "buildings",
                "Building color",
                &self.buildings,
                vec![
                    SegmentOption::new("plain", "Plain"),
                    SegmentOption::new("height", "Height"),
                    SegmentOption::new("colour", "OSM colour"),
                ],
            ),
            Control::slider_display(
                "duration",
                "Transition",
                self.duration_ms,
                0.0,
                4000.0,
                100.0,
                format!("{:.1} s", self.duration_ms / 1000.0),
            ),
            Control::stat("dd-stat", "Pick another option mid-fade: it starts from what shows."),
        ]
    }

    fn activate(&mut self, cx: &mut ProbeCx<'_>) {
        cx.emit(LabEffect::LoadStyleJson { json: self.build_style_json(), dark: false });
        if let Ok(center) = LatLng::new(40.7549, -73.9840) {
            cx.camera(CameraUpdate {
                mode: CameraUpdateMode::Jump,
                camera: CameraOptions {
                    center: Some(center),
                    zoom: Some(15.5),
                    pitch: Some(50.0),
                    bearing: Some(-29.0),
                    ..Default::default()
                },
                animation: AnimationOptions::default(),
                phase: GesturePhase::None,
            });
        }
    }

    fn on_control(&mut self, id: &str, value: ControlValue, cx: &mut ProbeCx<'_>) {
        match (id, value) {
            ("roads", ControlValue::String(v)) => {
                self.roads = v;
                cx.set_layer_property(ROADS, "line-color", &self.road_color().to_string());
            }
            ("width", ControlValue::String(v)) => {
                self.width = v;
                cx.set_layer_property(ROADS, "line-width", &self.road_width().to_string());
            }
            ("buildings", ControlValue::String(v)) => {
                self.buildings = v;
                cx.set_layer_property(BUILDINGS, "fill-extrusion-color", &self.building_color().to_string());
            }
            ("duration", ControlValue::Number(v)) => {
                self.duration_ms = v;
                self.sync_transitions(cx);
            }
            _ => {}
        }
    }
}
