//! A live forecast for the world's large cities, drawn with animated
//! weather icons.
//!
//! Each condition is one dynamic style image shared by every city showing it.
//! On Metal and WebGPU maps Vello renders all loaded icons into one GPU
//! texture per frame; elsewhere `vello_cpu` rasterizes them. Cities (Natural
//! Earth), icons (Meteocons), and forecast data (Open-Meteo) are fetched at
//! runtime when the showcase opens.

use mln_engine::camera::{CameraOptions, CameraUpdate, CameraUpdateMode};
use mln_engine::image::ImageFrame;
use mln_style::bitmap::PremultipliedImage;
use mln_style::geo::LatLng;
use mln_style::hash::HashMap;
use mln_style::image::{StyleImage, StyleImageSource};
use mln_style::size::Size;
use serde::Deserialize;
use serde_json::{Value, json};
use velato::model::{ImageAsset, fixed};
use velato::{Composition, RenderSink, Renderer};
use vello_cpu::kurbo::{Affine, Rect, Shape};
use vello_cpu::peniko::{BlendMode, Brush};
use vello_cpu::{Pixmap, RenderContext, Resources};

use crate::lab::{Control, ControlValue, HostState, LabEffect, Probe, ProbeCx, ProbeMeta, log_err};

#[cfg(not(target_family = "wasm"))]
mod gpu;

const SOURCE: &str = "lab-forecast";
const LAYER: &str = "lab-forecast";
const SIDE: u16 = 128;
const PIXEL_RATIO: f32 = 2.0;
/// Seconds that each forecast hour stays up during playback.
const HOUR_SECONDS: f64 = 2.0;

const CITIES_URL: &str =
    "https://cdn.jsdelivr.net/gh/nvkelso/natural-earth-vector@v5.1.2/geojson/ne_110m_populated_places_simple.geojson";
const ICONS_BASE_URL: &str = "https://cdn.jsdelivr.net/npm/@meteocons/lottie@0.1.0/fill";

const ICONS: [&str; 18] = [
    "clear-day",
    "clear-night",
    "mostly-clear-day",
    "mostly-clear-night",
    "partly-cloudy-day",
    "partly-cloudy-night",
    "overcast",
    "fog",
    "drizzle",
    "rain",
    "sleet",
    "snow",
    "partly-cloudy-day-rain",
    "partly-cloudy-night-rain",
    "partly-cloudy-day-snow",
    "partly-cloudy-night-snow",
    "thunderstorms-rain",
    "thunderstorms-hail",
];

/// The icon name for a WMO weather interpretation code.
fn icon(code: u8, day: bool) -> &'static str {
    let by_sun = |day_icon, night_icon| if day { day_icon } else { night_icon };
    match code {
        0 => by_sun("clear-day", "clear-night"),
        1 => by_sun("mostly-clear-day", "mostly-clear-night"),
        2 => by_sun("partly-cloudy-day", "partly-cloudy-night"),
        45 | 48 => "fog",
        51 | 53 | 55 => "drizzle",
        56 | 57 | 66 | 67 => "sleet",
        61 | 63 | 65 => "rain",
        71 | 73 | 75 | 77 => "snow",
        80..=82 => by_sun("partly-cloudy-day-rain", "partly-cloudy-night-rain"),
        85 | 86 => by_sun("partly-cloudy-day-snow", "partly-cloudy-night-snow"),
        95 => "thunderstorms-rain",
        96 | 99 => "thunderstorms-hail",
        _ => "overcast",
    }
}

/// Parses an icon. Velato clips a layer to every mask regardless of mode,
/// while the day icons subtract the cloud outline from the sun; rewrite
/// subtracting masks as a clip to everything outside their outline.
fn composition(file: &[u8]) -> Option<Composition> {
    let mut lottie: Value = serde_json::from_slice(file).ok()?;
    let masks = lottie["layers"].as_array_mut()?.iter_mut().filter_map(|layer| layer["masksProperties"].as_array_mut());
    for mask in masks.flatten().filter(|mask| mask["mode"] == "s") {
        mask["mode"] = json!("a");
        match &mut mask["pt"]["k"] {
            Value::Array(keyframes) => {
                keyframes.iter_mut().filter_map(|kf| kf["s"].as_array_mut()).flatten().for_each(surround);
            }
            outline => surround(outline),
        }
    }
    Composition::from_slice(serde_json::to_vec(&lottie).ok()?).ok()
}

/// Wraps a closed Bézier outline inside a large opposite-winding square so a
/// nonzero clip excludes the outline.
fn surround(outline: &mut Value) {
    const FAR: f64 = 4096.0;
    let mut take = |key: &str| -> Vec<[f64; 2]> { serde_json::from_value(outline[key].take()).unwrap_or_default() };
    let (mut at, mut inward, mut outward) = (take("v"), take("i"), take("o"));
    if at.len() < 3 || inward.len() != at.len() || outward.len() != at.len() {
        return;
    }
    let area2: f64 =
        (0..at.len()).map(|i| at[i][0] * at[(i + 1) % at.len()][1] - at[(i + 1) % at.len()][0] * at[i][1]).sum();
    if area2 > 0.0 {
        at.reverse();
        inward.reverse();
        outward.reverse();
        std::mem::swap(&mut inward, &mut outward);
    }
    let square = [[-FAR, -FAR], [FAR, -FAR], [FAR, FAR], [-FAR, FAR], [-FAR, -FAR]];
    let zero = [[0.0; 2]];
    let vertices = [&square[..], &at, &at[..1]].concat();
    let inward = [&zero.repeat(6), &inward[1..], &inward[..1]].concat();
    let outward = [&zero.repeat(5), &outward[..], &zero].concat();
    *outline = json!({ "c": true, "v": vertices, "i": inward, "o": outward });
}

fn draw_icon(
    renderer: &mut Renderer,
    composition: &Composition,
    seconds: f64,
    origin: Affine,
    canvas: &mut impl RenderSink,
) {
    let span = composition.frames.end - composition.frames.start;
    let frame = composition.frames.start + (seconds * composition.frame_rate).rem_euclid(span);
    let scale = Affine::scale(f64::from(SIDE) / composition.width.max(1) as f64);
    let _ = renderer.try_append(composition, frame, origin * scale, 1.0, canvas);
}

struct CpuRasterizer {
    canvas: CpuCanvas,
    pixmap: Pixmap,
    resources: Resources,
}

impl CpuRasterizer {
    fn new(side: u16) -> Self {
        Self {
            canvas: CpuCanvas(RenderContext::new(side, side)),
            pixmap: Pixmap::new(side, side),
            resources: Resources::new(),
        }
    }

    fn rasterize(&mut self, renderer: &mut Renderer, composition: &Composition, seconds: f64) -> Vec<u8> {
        let side = f64::from(SIDE);
        self.canvas.0.reset();
        self.canvas.push_clip_layer(Affine::IDENTITY, &Rect::new(0.0, 0.0, side, side));
        draw_icon(renderer, composition, seconds, Affine::IDENTITY, &mut self.canvas);
        self.canvas.pop_layer();
        self.canvas.0.flush();
        self.canvas.0.render(&mut self.pixmap, &mut self.resources);
        self.pixmap.data_as_u8_slice().to_vec()
    }
}

struct CpuCanvas(RenderContext);

impl RenderSink for CpuCanvas {
    fn push_layer(&mut self, blend: impl Into<BlendMode>, alpha: f32, transform: Affine, shape: &impl Shape) {
        self.0.set_transform(transform);
        self.0.push_layer(Some(&shape.to_path(0.1)), Some(blend.into()), Some(alpha), None, None);
    }

    fn push_clip_layer(&mut self, transform: Affine, shape: &impl Shape) {
        self.0.set_transform(transform);
        self.0.push_clip_layer(&shape.to_path(0.1));
    }

    fn pop_layer(&mut self) {
        self.0.pop_layer();
    }

    fn draw(&mut self, stroke: Option<&fixed::Stroke>, transform: Affine, brush: &fixed::Brush, shape: &impl Shape) {
        match brush {
            Brush::Solid(color) => self.0.set_paint(*color),
            Brush::Gradient(gradient) => self.0.set_paint(gradient.clone()),
            Brush::Image(_) => return,
        }
        self.0.set_transform(transform);
        let path = shape.to_path(0.1);
        if let Some(stroke) = stroke {
            self.0.set_stroke(stroke.clone());
            self.0.stroke_path(&path);
        } else {
            self.0.fill_path(&path);
        }
    }

    fn draw_image(&mut self, _: &ImageAsset, _: Affine, _: f64) {}
}

#[derive(Deserialize)]
struct PlacesCollection {
    features: Vec<PlaceFeature>,
}

#[derive(Deserialize)]
struct PlaceFeature {
    geometry: Option<PlaceGeometry>,
    properties: PlaceProperties,
}

#[derive(Deserialize)]
struct PlaceGeometry {
    coordinates: [f64; 2],
}

#[derive(Deserialize)]
struct PlaceProperties {
    name: Option<String>,
    pop_max: Option<f64>,
}

/// Parses Natural Earth populated places into `(name, lon, lat)` sorted largest
/// first, with coordinates rounded to two decimal places for the forecast query.
fn parse_cities(body: &str) -> Option<Vec<(String, f64, f64)>> {
    let collection: PlacesCollection = serde_json::from_str(body).ok()?;
    let mut ranked: Vec<(f64, String, f64, f64)> = collection
        .features
        .into_iter()
        .filter_map(|feature| {
            let [lon, lat] = feature.geometry?.coordinates;
            let name = feature.properties.name?;
            let round = |v: f64| (v * 100.0).round() / 100.0;
            Some((feature.properties.pop_max.unwrap_or(0.0), name, round(lon), round(lat)))
        })
        .collect();
    if ranked.is_empty() {
        return None;
    }
    ranked.sort_by(|a, b| b.0.total_cmp(&a.0));
    Some(ranked.into_iter().map(|(_, name, lon, lat)| (name, lon, lat)).collect())
}

#[derive(Deserialize)]
struct Place {
    hourly: Hourly,
}

#[derive(Deserialize)]
struct Hourly {
    time: Vec<i64>,
    temperature_2m: Vec<Option<f64>>,
    weather_code: Vec<Option<u8>>,
    is_day: Vec<Option<u8>>,
}

struct Icons {
    ids: Vec<String>,
    compositions: Vec<Option<Composition>>,
    renderer: Renderer,
    seconds: f64,
    cpu: Option<CpuRasterizer>,
    #[cfg(not(target_family = "wasm"))]
    gpu: Option<gpu::Painter>,
}

impl Icons {
    fn empty() -> Self {
        Self {
            ids: ICONS.iter().map(|name| format!("forecast-{name}")).collect(),
            compositions: vec![None; ICONS.len()],
            renderer: Renderer::new(),
            seconds: 0.0,
            cpu: None,
            #[cfg(not(target_family = "wasm"))]
            gpu: None,
        }
    }

    fn has_any(&self) -> bool {
        self.compositions.iter().any(Option::is_some)
    }

    fn register(&self, cx: &mut ProbeCx<'_>) {
        let size = Size::new(u32::from(SIDE), u32::from(SIDE));
        for id in &self.ids {
            let source = StyleImageSource::Dynamic(size);
            if let Ok(image) = StyleImage::new(id.clone(), source, PIXEL_RATIO, false, vec![], vec![], None, None, None)
            {
                cx.set_style_image(image);
            }
        }
    }

    fn publish(&mut self, cx: &mut ProbeCx<'_>) {
        if !cx.map.style_document_loaded() || !self.has_any() {
            return;
        }
        #[cfg(not(target_family = "wasm"))]
        if let Some(device) = cx.map.device() {
            if self.gpu.as_ref().is_none_or(|painter| !painter.matches(device)) {
                self.gpu = gpu::Painter::new(device, self.ids.len(), u32::from(SIDE));
            }
            if let Some(frames) = self.gpu.as_mut().and_then(|painter| {
                painter.render_frames(&self.ids, &self.compositions, &mut self.renderer, self.seconds)
            }) {
                log_err(cx.map.update_style_images(frames));
                return;
            }
        } else {
            self.gpu = None;
        }

        let size = Size::new(u32::from(SIDE), u32::from(SIDE));
        let cpu = self.cpu.get_or_insert_with(|| CpuRasterizer::new(SIDE));
        let frames: Vec<_> = self
            .ids
            .iter()
            .zip(&self.compositions)
            .filter_map(|(id, comp)| {
                let comp = comp.as_ref()?;
                let bytes = cpu.rasterize(&mut self.renderer, comp, self.seconds);
                Some((id.as_str(), ImageFrame::Pixels(PremultipliedImage::from_vec(size, bytes))))
            })
            .collect();
        log_err(cx.map.update_style_images(frames));
    }

    fn remove(&mut self, cx: &mut ProbeCx<'_>) {
        for id in &self.ids {
            cx.remove_style_image(id);
        }
        #[cfg(not(target_family = "wasm"))]
        {
            self.gpu = None;
        }
    }
}

pub(crate) struct ForecastProbe {
    cities: Vec<(String, f64, f64)>,
    icons: Icons,
    /// The hours of the loaded forecast, as Unix seconds.
    hours: Vec<i64>,
    features: Option<String>,
    attached: bool,
    cities_request: Option<u64>,
    forecast_request: Option<u64>,
    icon_requests: HashMap<u64, usize>,
    failed: bool,
    hour: usize,
    playing: bool,
    since_hour: f64,
}

impl Default for ForecastProbe {
    fn default() -> Self {
        Self {
            cities: vec![],
            icons: Icons::empty(),
            hours: vec![],
            features: None,
            attached: false,
            cities_request: None,
            forecast_request: None,
            icon_requests: HashMap::default(),
            failed: false,
            hour: 0,
            playing: true,
            since_hour: 0.0,
        }
    }
}

impl ForecastProbe {
    pub(crate) fn build_style_json() -> String {
        json!({
            "version": 8,
            "name": "Forecast",
            "glyphs": "https://tiles.openfreemap.org/fonts/{fontstack}/{range}.pbf",
            "sources": { "earth": { "type": "vector", "url": "https://tiles.openfreemap.org/planet" } },
            "layers": [
                { "id": "land", "type": "background", "paint": { "background-color": "#2c3c4e" } },
                {
                    "id": "ice", "type": "fill", "source": "earth", "source-layer": "landcover",
                    "filter": ["==", "class", "ice"], "paint": { "fill-color": "#3a4b5e" }
                },
                {
                    "id": "water", "type": "fill", "source": "earth", "source-layer": "water",
                    "paint": { "fill-color": "#17222f" }
                },
                {
                    "id": "borders", "type": "line", "source": "earth", "source-layer": "boundary",
                    "filter": ["all", ["==", "admin_level", 2], ["!=", "maritime", 1]],
                    "paint": { "line-color": "#465a70", "line-width": 0.8 }
                }
            ]
        })
        .to_string()
    }

    fn forecast_url(&self) -> String {
        let join = |pick: fn(&(String, f64, f64)) -> f64| {
            self.cities.iter().map(|city| pick(city).to_string()).collect::<Vec<_>>().join(",")
        };
        format!(
            "https://api.open-meteo.com/v1/forecast?latitude={}&longitude={}\
             &hourly=temperature_2m,weather_code,is_day&forecast_hours=48&timeformat=unixtime",
            join(|city| city.2),
            join(|city| city.1)
        )
    }

    /// Keeps the forecast as one feature per city carrying all 48 hours, so
    /// switching hours updates only two layout properties.
    fn load_forecast(&mut self, body: &str) -> Option<()> {
        let places: Vec<Place> = serde_json::from_str(body).ok()?;
        let hours = places.first()?.hourly.time.clone();
        let features: Vec<_> = self
            .cities
            .iter()
            .zip(&places)
            .enumerate()
            .filter(|(_, (_, place))| {
                let h = &place.hourly;
                [h.temperature_2m.len(), h.weather_code.len(), h.is_day.len()] == [hours.len(); 3]
            })
            .map(|(rank, ((name, longitude, latitude), place))| {
                let h = &place.hourly;
                let icons: Vec<_> = h
                    .weather_code
                    .iter()
                    .zip(&h.is_day)
                    .map(|(code, day)| {
                        let name = icon(code.unwrap_or(3), day.unwrap_or(1) == 1);
                        ICONS.iter().position(|&icon| icon == name).unwrap_or(0)
                    })
                    .collect();
                let degrees: Vec<_> = h.temperature_2m.iter().map(|t| t.unwrap_or(0.0).round() as i32).collect();
                json!({
                    "type": "Feature",
                    "geometry": { "type": "Point", "coordinates": [longitude, latitude] },
                    "properties": { "name": name, "rank": rank, "icons": icons, "degrees": degrees }
                })
            })
            .collect();
        self.features = Some(json!({ "type": "FeatureCollection", "features": features }).to_string());
        self.hours = hours;
        self.hour = 0;
        Some(())
    }

    fn attach(&mut self, cx: &mut ProbeCx<'_>) {
        let Some(features) = &self.features else { return };
        if self.attached || !cx.map.style_document_loaded() {
            return;
        }
        self.icons.register(cx);
        cx.add_source_json(
            SOURCE,
            &format!(r#"{{"type":"geojson","attribution":"Weather data by Open-Meteo.com","data":{features}}}"#),
        );
        cx.add_layer_json(
            &json!({
                "id": LAYER, "source": SOURCE, "type": "symbol",
                "layout": {
                    "icon-image": icon_image_expr(&self.icons.ids, self.hour),
                    "icon-size": ["interpolate", ["linear"], ["zoom"], 1, 0.55, 5, 0.85],
                    "text-field": text_field_expr(self.hour),
                    "text-font": ["Noto Sans Regular"],
                    "text-size": 12, "text-anchor": "top", "text-offset": [0, 1.5], "text-line-height": 1.15,
                    "symbol-sort-key": ["get", "rank"]
                },
                "paint": { "text-color": "#eef2f6", "text-halo-color": "#1c2836", "text-halo-width": 1.4 }
            })
            .to_string(),
            None,
        );
        self.attached = true;
        self.icons.publish(cx);
    }

    fn show_hour(&mut self, hour: usize, cx: &mut ProbeCx<'_>) {
        if hour == self.hour || hour >= self.hours.len() {
            return;
        }
        self.hour = hour;
        cx.set_layer_property(LAYER, "icon-image", &icon_image_expr(&self.icons.ids, self.hour).to_string());
        cx.set_layer_property(LAYER, "text-field", &text_field_expr(self.hour).to_string());
    }

    /// "Wed 14:00 UTC" for the selected hour.
    fn hour_label(&self) -> String {
        let Some(time) = self.hours.get(self.hour) else { return String::new() };
        let day = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"][time.div_euclid(86_400).rem_euclid(7) as usize];
        format!("{day} {:02}:00 UTC", time.rem_euclid(86_400) / 3600)
    }
}

fn icon_image_expr(ids: &[String], hour: usize) -> Value {
    json!(["image", ["at", ["at", hour, ["get", "icons"]], ["literal", ids]]])
}

fn text_field_expr(hour: usize) -> Value {
    json!(["format",
        ["concat", ["to-string", ["at", hour, ["get", "degrees"]]], "°"],
        { "font-scale": 1.3, "text-font": ["literal", ["Noto Sans Bold"]] },
        "\n", {},
        ["get", "name"], {}])
}

impl Probe for ForecastProbe {
    fn meta(&self) -> ProbeMeta {
        ProbeMeta {
            id: "forecast",
            title: "Forecast",
            icon: "cloud-sun",
            description: "Animated weather icons for world cities, from a live forecast.",
            needs_tap: false,
            owns_style: true,
        }
    }

    fn controls(&self, _: &HostState) -> Vec<Control> {
        if self.hours.is_empty() {
            let status = if self.failed { "The forecast could not be loaded" } else { "Loading the forecast…" };
            return vec![Control::stat("status", status)];
        }
        vec![
            Control::slider_display(
                "hour",
                "Time",
                self.hour as f64,
                0.0,
                (self.hours.len() - 1) as f64,
                1.0,
                self.hour_label(),
            ),
            Control::play("play", "Play", "Pause", self.playing),
            Control::stat("credit", "Open-Meteo · Meteocons · Natural Earth"),
        ]
    }

    fn activate(&mut self, cx: &mut ProbeCx<'_>) {
        self.cities_request = Some(cx.fetch_json(CITIES_URL));
        for (index, name) in ICONS.iter().enumerate() {
            let id = cx.fetch_json(format!("{ICONS_BASE_URL}/{name}.json"));
            self.icon_requests.insert(id, index);
        }
        cx.emit(LabEffect::SetProjection(None));
        cx.emit(LabEffect::LoadStyleJson { json: Self::build_style_json(), dark: true });
        cx.camera(CameraUpdate {
            mode: CameraUpdateMode::Jump,
            camera: CameraOptions {
                center: LatLng::new(48.0, 9.0).ok(),
                zoom: Some(3.4),
                pitch: Some(0.0),
                bearing: Some(0.0),
                ..Default::default()
            },
            ..Default::default()
        });
    }

    fn on_style_loaded(&mut self, cx: &mut ProbeCx<'_>) {
        self.attached = false;
        self.attach(cx);
    }

    fn on_fetch_result(&mut self, request_id: u64, result: Result<String, String>, cx: &mut ProbeCx<'_>) -> bool {
        if self.cities_request == Some(request_id) {
            self.cities_request = None;
            if let Some(cities) = result.ok().and_then(|body| parse_cities(&body)) {
                self.cities = cities;
                self.forecast_request = Some(cx.fetch_json(self.forecast_url()));
            } else {
                self.failed = true;
            }
            return true;
        }
        if self.forecast_request == Some(request_id) {
            self.forecast_request = None;
            self.failed = result.ok().and_then(|body| self.load_forecast(&body)).is_none();
            self.attach(cx);
            return true;
        }
        if let Some(index) = self.icon_requests.remove(&request_id) {
            if let Some(comp) = result.ok().and_then(|body| composition(body.as_bytes())) {
                self.icons.compositions[index] = Some(comp);
                if self.attached {
                    self.icons.publish(cx);
                }
            }
            return true;
        }
        false
    }

    fn on_control(&mut self, id: &str, value: ControlValue, cx: &mut ProbeCx<'_>) {
        match (id, value) {
            ("play", ControlValue::Trigger | ControlValue::Bool(_)) => {
                self.playing = !self.playing;
                self.since_hour = 0.0;
            }
            ("hour", ControlValue::Number(hour)) => {
                self.playing = false;
                self.show_hour(hour.round().max(0.0) as usize, cx);
            }
            _ => {}
        }
    }

    fn needs_tick(&self) -> bool {
        self.features.is_some() && self.icons.has_any()
    }

    fn tick(&mut self, dt_ms: f64, cx: &mut ProbeCx<'_>) -> bool {
        self.icons.seconds += dt_ms / 1000.0;
        if self.attached {
            self.icons.publish(cx);
        }
        if !self.playing {
            return false;
        }
        self.since_hour += dt_ms / 1000.0;
        if self.since_hour < HOUR_SECONDS {
            return false;
        }
        self.since_hour = 0.0;
        self.show_hour((self.hour + 1) % self.hours.len().max(1), cx);
        true
    }

    fn deactivate(&mut self, cx: &mut ProbeCx<'_>) {
        cx.remove_layer(LAYER);
        cx.remove_source(SOURCE);
        self.icons.remove(cx);
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use mln_engine::{Context, ContextOptions, MapOptions};

    use super::*;
    use crate::lab::Lab;

    /// Minimal animated Lottie square whose position moves over 30 frames.
    const SAMPLE_LOTTIE: &str = r#"{
        "v": "5.7.4", "fr": 30, "ip": 0, "op": 30, "w": 64, "h": 64, "nm": "test",
        "layers": [{
            "ty": 4, "nm": "dot", "ip": 0, "op": 30, "st": 0,
            "ks": {
                "o": { "a": 0, "k": 100 },
                "r": { "a": 0, "k": 0 },
                "p": { "a": 1, "k": [
                    { "t": 0, "s": [16, 32, 0], "e": [48, 32, 0], "i": {"x":0.5,"y":0.5}, "o": {"x":0.5,"y":0.5} },
                    { "t": 30, "s": [48, 32, 0] }
                ] },
                "a": { "a": 0, "k": [0, 0, 0] },
                "s": { "a": 0, "k": [100, 100, 100] }
            },
            "shapes": [
                { "ty": "rc", "p": { "a": 0, "k": [0, 0] }, "s": { "a": 0, "k": [24, 24] }, "r": { "a": 0, "k": 0 } },
                { "ty": "fl", "c": { "a": 0, "k": [1, 0.7, 0.1, 1] }, "o": { "a": 0, "k": 100 } }
            ]
        }]
    }"#;

    const SAMPLE_CITIES: &str = r#"{
        "type": "FeatureCollection",
        "features": [
            {"type":"Feature","geometry":{"type":"Point","coordinates":[-73.981,40.751]},"properties":{"name":"New York","pop_max":19000000}},
            {"type":"Feature","geometry":{"type":"Point","coordinates":[139.754,35.689]},"properties":{"name":"Tokyo","pop_max":35000000}}
        ]
    }"#;

    fn fetch_effects(effects: &[LabEffect]) -> Vec<(u64, String)> {
        effects
            .iter()
            .filter_map(|effect| match effect {
                LabEffect::FetchJson { request_id, url } => Some((*request_id, url.clone())),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn weather_codes_pick_an_icon_for_day_and_for_night() {
        assert_eq!(icon(0, true), "clear-day");
        assert_eq!(icon(0, false), "clear-night");
        assert_eq!(icon(63, false), "rain");
        assert_eq!(icon(81, false), "partly-cloudy-night-rain");
        assert_eq!(icon(3, true), "overcast");
        for code in 0..=99 {
            for day in [true, false] {
                assert!(ICONS.contains(&icon(code, day)), "no artwork for code {code}");
            }
        }
    }

    #[test]
    fn cities_are_sorted_by_population_from_natural_earth_geojson() {
        let cities = parse_cities(SAMPLE_CITIES).unwrap();
        assert_eq!(cities, vec![("Tokyo".into(), 139.75, 35.69), ("New York".into(), -73.98, 40.75)]);
    }

    #[test]
    fn subtract_masks_are_rewritten_to_exclude_the_masked_outline() {
        // A full-canvas orange square with a subtracting mask over its center.
        let masked = r#"{
            "v": "5.7.4", "fr": 30, "ip": 0, "op": 30, "w": 64, "h": 64,
            "layers": [{
                "ty": 4, "ip": 0, "op": 30, "st": 0, "hasMask": true,
                "ks": {
                    "o": {"a":0,"k":100}, "r": {"a":0,"k":0}, "p": {"a":0,"k":[32,32,0]},
                    "a": {"a":0,"k":[0,0,0]}, "s": {"a":0,"k":[100,100,100]}
                },
                "masksProperties": [{
                    "mode": "s",
                    "pt": {"a":0,"k":{"c":true,"v":[[-16,-16],[16,-16],[16,16],[-16,16]],"i":[[0,0],[0,0],[0,0],[0,0]],"o":[[0,0],[0,0],[0,0],[0,0]]}}
                }],
                "shapes": [
                    { "ty": "rc", "p": {"a":0,"k":[0,0]}, "s": {"a":0,"k":[64,64]}, "r": {"a":0,"k":0} },
                    { "ty": "fl", "c": {"a":0,"k":[1,0.7,0.1,1]}, "o": {"a":0,"k":100} }
                ]
            }]
        }"#;
        let comp = composition(masked.as_bytes()).unwrap();
        let mut renderer = Renderer::new();
        let mut cpu = CpuRasterizer::new(SIDE);
        let pixels = cpu.rasterize(&mut renderer, &comp, 0.0);
        let alpha = |x: usize, y: usize| pixels[(y * usize::from(SIDE) + x) * 4 + 3];
        assert!(alpha(8, 8) > 200, "outside mask stays visible");
        assert_eq!(alpha(64, 64), 0, "inside subtracting mask is cut out");
    }

    #[test]
    fn hour_labels_name_the_day_and_hour_in_utc() {
        // 2026-12-16 08:00 UTC, a Wednesday.
        let probe = ForecastProbe { hours: vec![1_797_408_000], ..Default::default() };
        assert_eq!(probe.hour_label(), "Wed 08:00 UTC");
    }

    #[test]
    fn icons_animate_without_editing_the_style_and_a_new_hour_edits_it() {
        let context = Context::with_registry(&ContextOptions::default(), crate::registry()).unwrap();
        let mut map = context.create_map(MapOptions::default()).unwrap();
        map.load_style_json(r#"{"version":8,"sources":{},"layers":[]}"#);
        map.process_events();
        let reader = map.update_reader();
        let mut lab = Lab::new();
        let effects = lab.select_probe(Some("forecast"), &mut map);
        let fetches = fetch_effects(&effects);
        let (cities_req, _) = fetches.iter().find(|(_, url)| url == CITIES_URL).unwrap();
        let icon_reqs: Vec<_> = fetches.iter().filter(|(_, url)| url.starts_with(ICONS_BASE_URL)).collect();
        assert_eq!(icon_reqs.len(), ICONS.len());
        let _ = lab.on_style_loaded(&mut map);
        assert!(!lab.needs_tick());

        // Deliver cities -> triggers Open-Meteo request ordered by population.
        let after_cities = lab.on_fetch_result(*cities_req, Ok(SAMPLE_CITIES.to_owned()), &mut map);
        let (forecast_req, forecast_url) = fetch_effects(&after_cities).into_iter().next().unwrap();
        assert!(
            forecast_url
                .starts_with("https://api.open-meteo.com/v1/forecast?latitude=35.69,40.75&longitude=139.75,-73.98")
        );

        for (req, _) in icon_reqs {
            let _ = lab.on_fetch_result(*req, Ok(SAMPLE_LOTTIE.to_owned()), &mut map);
        }
        let body = r#"[
            {"hourly":{"time":[1797408000,1797411600],"temperature_2m":[5.4,6.6],"weather_code":[0,63],"is_day":[1,1]}},
            {"hourly":{"time":[1797408000,1797411600],"temperature_2m":[-2.0,null],"weather_code":[73,73],"is_day":[0,0]}}
        ]"#;
        let _ = lab.on_fetch_result(forecast_req, Ok(body.to_owned()), &mut map);
        assert!(lab.needs_tick());
        let first = reader.latest().unwrap();
        assert_eq!(first.parameters.image_frames.len(), ICONS.len());

        let _ = lab.tick(100.0, &mut map);
        let moved = reader.latest().unwrap();
        assert!(std::sync::Arc::ptr_eq(&first.parameters.style, &moved.parameters.style));
        assert_ne!(first.generation, moved.generation);

        let _ = lab.set_control("hour", ControlValue::Number(1.0), &mut map);
        let next_hour = reader.latest().unwrap();
        assert!(!std::sync::Arc::ptr_eq(&moved.parameters.style, &next_hour.parameters.style));
        assert_eq!(next_hour.parameters.image_frames.len(), ICONS.len());
    }

    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn a_gpu_map_draws_the_icons_from_one_shared_texture() {
        use mln_engine::MapTarget;
        use mln_engine::map::MapMode;
        use mln_engine::target::Device;

        let size = Size::new(256, 256);
        let device = Device::WebGpu(mln_webgpu::Device::new(None).unwrap());
        let context = Context::with_registry(&ContextOptions::default(), crate::registry()).unwrap();
        let mut map = context.create_map(MapOptions { map_mode: MapMode::Static, size, ..Default::default() }).unwrap();
        map.set_target(MapTarget::Offscreen { size, device: Some(device) }).unwrap();
        map.set_style_json(r#"{"version":8,"sources":{},"layers":[]}"#).unwrap();
        let mut lab = Lab::new();
        let fetches = fetch_effects(&lab.select_probe(Some("forecast"), &mut map));
        let (cities_req, _) = fetches.iter().find(|(_, url)| url == CITIES_URL).unwrap();
        let _ = lab.on_style_loaded(&mut map);
        for (req, url) in &fetches {
            if url.starts_with(ICONS_BASE_URL) {
                let _ = lab.on_fetch_result(*req, Ok(SAMPLE_LOTTIE.to_owned()), &mut map);
            }
        }
        let after_cities = lab.on_fetch_result(*cities_req, Ok(SAMPLE_CITIES.to_owned()), &mut map);
        let (forecast_req, _) = fetch_effects(&after_cities).into_iter().next().unwrap();
        let body = r#"[{"hourly":{"time":[1797408000],"temperature_2m":[5.4],"weather_code":[63],"is_day":[1]}}]"#;
        let _ = lab.on_fetch_result(forecast_req, Ok(body.to_owned()), &mut map);
        map.update_camera(&CameraUpdate {
            camera: CameraOptions { center: LatLng::new(35.69, 139.75).ok(), zoom: Some(5.0), ..Default::default() },
            ..Default::default()
        });

        let first = map.render_still().unwrap();
        assert!(first.data.as_chunks::<4>().0.iter().any(|pixel| pixel[3] > 0));
        let update = map.update_reader().latest().unwrap();
        let sources: Vec<_> = update
            .parameters
            .image_frames
            .values()
            .map(|frame| match &**frame {
                ImageFrame::Texture { source, .. } => std::sync::Arc::as_ptr(source).cast::<()>(),
                ImageFrame::Pixels(_) => std::ptr::null(),
            })
            .collect();
        assert_eq!(sources.len(), ICONS.len());
        assert!(sources.iter().all(|source| !source.is_null() && *source == sources[0]));

        let _ = lab.tick(400.0, &mut map);
        assert_ne!(first.data, map.render_still().unwrap().data);
    }

    #[test]
    fn a_failed_forecast_says_so() {
        let context = Context::with_registry(&ContextOptions::default(), crate::registry()).unwrap();
        let mut map = context.create_map(MapOptions::default()).unwrap();
        let mut lab = Lab::new();
        let fetches = fetch_effects(&lab.select_probe(Some("forecast"), &mut map));
        let (cities_req, _) = fetches.iter().find(|(_, url)| url == CITIES_URL).unwrap();
        let _ = lab.on_fetch_result(*cities_req, Err("offline".to_owned()), &mut map);
        let controls = lab.snapshot().active.unwrap().controls;
        assert_eq!(controls.len(), 1);
        assert!(!lab.needs_tick());
    }
}
