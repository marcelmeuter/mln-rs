import assert from "node:assert/strict";
import { test } from "node:test";

import {
  DEFAULT_FOV,
  applyViewStateToUrl,
  cameraFromHash,
  extractLodFromControls,
  hashFromCamera,
  parseUrl,
} from "./url-state.ts";

test("parseUrl reads defaults on an empty URL", () => {
  const parsed = parseUrl("", "");
  assert.equal(parsed.view.style, null);
  assert.equal(parsed.view.probe, null);
  assert.equal(parsed.view.projection, null);
  assert.equal(parsed.view.freeBearing, false);
  assert.equal(parsed.view.compare, false);
  assert.equal(parsed.view.debug, false);
  assert.equal(parsed.view.capDrapeMemory, false);
  assert.deepEqual(parsed.view.tools, {
    label_boxes: false,
    inspect: false,
    tile_borders: false,
    tile_colors: false,
  });
  assert.deepEqual(parsed.view.lod, {
    preset: "default",
    zoomTolerance: null,
    zoomShift: 0,
  });
  assert.equal(parsed.view.roll, 0);
  assert.equal(parsed.view.fov, DEFAULT_FOV);
  assert.equal(parsed.hashCamera, null);
  assert.equal(parsed.localIdeographs, true);
});

test("parseUrl and applyViewStateToUrl round-trip custom style URLs, tools, LOD, and camera extras", () => {
  const customStyle = "https://example.org/styles/outdoor.json?key=abc";
  const base = new URL("https://demo.example/?workers=2&backend=webgl2");
  const written = applyViewStateToUrl(
    base,
    {
      style: customStyle,
      probe: "roof-gallery",
      projection: "globe",
      freeBearing: true,
      compare: true,
      debug: true,
      capDrapeMemory: true,
      tools: {
        label_boxes: true,
        inspect: true,
        tile_borders: true,
        tile_colors: false,
      },
      lod: {
        preset: "gl-js",
        zoomTolerance: null,
        zoomShift: -1.5,
      },
      roll: 12.5,
      fov: 50,
    },
    "liberty",
    "#13/52.37/4.89/15/45",
  );

  // Unmanaged harness params stay intact.
  assert.equal(written.searchParams.get("workers"), "2");
  assert.equal(written.searchParams.get("backend"), "webgl2");
  assert.equal(written.searchParams.get("style"), customStyle);
  assert.equal(written.searchParams.get("lod"), "gl-js");
  assert.equal(written.searchParams.has("zoom-tolerance"), false);
  assert.equal(written.searchParams.get("zoom-shift"), "-1.5");
  assert.equal(written.searchParams.get("roll"), "12.5");
  assert.equal(written.searchParams.get("fov"), "50");
  assert.equal(written.hash, "#13/52.37/4.89/15/45");

  const parsed = parseUrl(written.search, written.hash);
  assert.equal(parsed.view.style, customStyle);
  assert.equal(parsed.view.probe, "roof-gallery");
  assert.equal(parsed.view.projection, "globe");
  assert.equal(parsed.view.freeBearing, true);
  assert.equal(parsed.view.compare, true);
  assert.equal(parsed.view.debug, true);
  assert.equal(parsed.view.capDrapeMemory, true);
  assert.deepEqual(parsed.view.tools, {
    label_boxes: true,
    inspect: true,
    tile_borders: true,
    tile_colors: false,
  });
  assert.deepEqual(parsed.view.lod, {
    preset: "gl-js",
    zoomTolerance: null,
    zoomShift: -1.5,
  });
  assert.equal(parsed.view.roll, 12.5);
  assert.equal(parsed.view.fov, 50);
  assert.deepEqual(parsed.hashCamera, [52.37, 4.89, 13, 15, 45]);
});

test("applyViewStateToUrl omits default style, default LOD, and default roll/fov", () => {
  const base = new URL(
    "https://demo.example/?style=dark&lod=by-size&zoom-tolerance=1&zoom-shift=1&roll=10&fov=60&inspect=",
  );
  const cleaned = applyViewStateToUrl(
    base,
    {
      style: "liberty",
      probe: null,
      projection: null,
      freeBearing: false,
      compare: false,
      debug: false,
      capDrapeMemory: false,
      tools: {
        label_boxes: false,
        inspect: false,
        tile_borders: false,
        tile_colors: false,
      },
      lod: {
        preset: "default",
        zoomTolerance: null,
        zoomShift: 0,
      },
      roll: 0,
      fov: DEFAULT_FOV,
    },
    "liberty",
  );
  assert.equal(cleaned.search, "");
});

test("custom zoom-tolerance without preset round-trips cleanly", () => {
  const base = new URL("https://demo.example/");
  const written = applyViewStateToUrl(
    base,
    {
      ...parseUrl("", "").view,
      lod: { preset: null, zoomTolerance: 1.5, zoomShift: 0.5 },
    },
    "liberty",
  );
  assert.equal(written.searchParams.has("lod"), false);
  assert.equal(written.searchParams.get("zoom-tolerance"), "1.5");
  assert.equal(written.searchParams.get("zoom-shift"), "0.5");

  const parsed = parseUrl(written.search, "");
  assert.deepEqual(parsed.view.lod, {
    preset: null,
    zoomTolerance: 1.5,
    zoomShift: 0.5,
  });
});

test("extractLodFromControls reads preset, custom tolerance, and shift", () => {
  assert.deepEqual(
    extractLodFromControls([
      {
        id: "preset",
        label: "Preset",
        type: "segmented",
        value: "",
        options: [],
      },
      {
        id: "zoom-tolerance",
        label: "Zoom tolerance",
        type: "slider",
        value: 1,
        min: 0,
        max: 8,
        step: 0.5,
        unit: "",
      },
      {
        id: "zoom-shift",
        label: "Zoom shift",
        type: "slider",
        value: -0.5,
        min: -3,
        max: 3,
        step: 0.5,
        unit: "",
      },
    ]),
    { preset: null, zoomTolerance: 1, zoomShift: -0.5 },
  );
});

test("cameraFromHash and hashFromCamera preserve coordinates and omit zero bearing/pitch", () => {
  const flat = hashFromCamera([52.37, 4.89, 13, 0, 0]);
  assert.equal(flat, "#13/52.37/4.89");
  assert.deepEqual(cameraFromHash(flat), [52.37, 4.89, 13, 0, 0]);

  const tilted = hashFromCamera([52.37, 4.89, 13, -30.2, 45]);
  assert.equal(tilted, "#13/52.37/4.89/-30.2/45");
  assert.deepEqual(cameraFromHash(tilted), [52.37, 4.89, 13, -30.2, 45]);
});
