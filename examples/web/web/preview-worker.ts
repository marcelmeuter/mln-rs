// The style picker's previews (previews.ts), in a Web Worker of their own:
// lazily creates one WebMap per visible style card as it enters the viewport,
// pauses off-screen cards, and frees maps when cards unmount. Terminating the
// worker when the Styles tab closes frees all remaining GPU and worker memory.
//
// The page names this worker `webgl2` where the maps draw with WebGL2: it
// then runs that build of the module (pkg/webgl). A browser gives a Web
// Worker only a few WebGL2 contexts (Chromium four), so there the maps all
// draw with the context of one canvas of the worker's own, a whole frame at
// a time, and each frame goes from it to its preview's canvas as a bitmap.
// With WebGPU, each map draws into its preview's canvas.

import type { WebMap } from "./pkg/mln_web.js";
import type {
  Bindings,
  Camera,
  FromPreviews,
  FromTileWorker,
  Preview,
  ProjectionType,
  StartPreviews,
  ToPreviews,
} from "./protocol.ts";

const webgl2 = self.name === "webgl2";

const bindings: Promise<
  Bindings<
    | "WebMap"
    | "mlnWebStopPump"
    | "mlnWebConfigureTileWorkers"
    | "mlnWebEnsureTileWorkers"
  >
> = webgl2 ? import("./pkg/webgl/mln_web.js") : import("./pkg/mln_web.js");

let stopped = false;
// Stops the instance's work between frames, once it has started.
let stopPump = () => {};

function fatal(error: unknown) {
  if (stopped) return;
  stopped = true;
  try {
    stopPump();
  } catch {
    // The instance panicked: nothing runs in it any more.
  }
  const message: FromPreviews = {
    type: "fatal",
    message: self.mlnPanic ?? String(error),
  };
  postMessage(message);
}

// Calls into the instance, unless the previews have stopped.
function guard(f: () => void) {
  if (stopped) return;
  try {
    f();
  } catch (error) {
    fatal(error);
  }
}

// What throws outside `guard`: a fetch's or an image decode's completion.
addEventListener("error", (event) => fatal(event.error ?? event.message));
addEventListener("unhandledrejection", (event) => fatal(event.reason));

interface PreviewEntry {
  map: WebMap;
  show: ImageBitmapRenderingContext | null;
  canvas: OffscreenCanvas;
  shownCamera: Camera;
}

interface PreviewSlot {
  camera: Camera;
  visible: boolean;
  entry?: PreviewEntry;
}

// Single source of truth per preview id; slot identity distinguishes rapid
// remove + re-add while an async WebMap.create() is still in flight.
const slots = new Map<string, PreviewSlot>();

// With WebGL2, the canvas that every map draws into.
const shared = webgl2 ? new OffscreenCanvas(1, 1) : null;
let size: [number, number] = [1, 1];
let ratio = 1;
let currentProjection: ProjectionType | null = null;
let fallbackFontFaces: string | null = null;
let localIdeographs = true;

function fit(canvas: OffscreenCanvas) {
  canvas.width = Math.max(1, Math.floor(size[0] * ratio));
  canvas.height = Math.max(1, Math.floor(size[1] * ratio));
}

const sameCamera = (a: Camera, b: Camera) =>
  a.every((value, i) => value === b[i]);

let createPreview:
  | ((preview: Preview, slot: PreviewSlot) => Promise<void>)
  | null = null;
let ensureTileWorkers: (() => Promise<void>) | null = null;
// Messages arriving before wasm initialization completes.
let early: ToPreviews[] | null = [];

onmessage = ({ data }: MessageEvent<ToPreviews>) => {
  if (data.type === "ping") {
    postMessage({ type: "pong", id: data.id } satisfies FromPreviews);
  } else if (data.type === "start") {
    run(data).catch(fatal);
  } else if (early) {
    early.push(data);
  } else {
    guard(() => handle(data));
  }
};

function removeSlot(id: string) {
  const existing = slots.get(id);
  if (!existing) return;
  slots.delete(id);
  if (existing.entry) {
    try {
      existing.entry.map.free();
    } catch {
      // Ignore double-free or trapped instance teardown.
    }
  }
}

function handle(data: ToPreviews) {
  switch (data.type) {
    case "add": {
      const { preview } = data;
      removeSlot(preview.id);
      const slot: PreviewSlot = { camera: preview.camera, visible: true };
      slots.set(preview.id, slot);
      if (createPreview) {
        void createPreview(preview, slot).catch(fatal);
      }
      break;
    }
    case "remove":
      removeSlot(data.id);
      break;
    case "visibility": {
      const slot = slots.get(data.id);
      if (slot) slot.visible = data.visible;
      break;
    }
    case "cameras":
      for (const [id, camera] of Object.entries(data.cameras)) {
        const slot = slots.get(id);
        if (slot) slot.camera = camera;
      }
      break;
    case "projection":
      currentProjection = data.projection;
      for (const slot of slots.values()) {
        slot.entry?.map.set_projection(data.projection ?? undefined);
      }
      break;
    case "resize":
      size = [data.width, data.height];
      for (const slot of slots.values()) {
        if (!slot.entry) continue;
        if (slot.entry.show) fit(slot.entry.canvas);
        slot.entry.map.resize(data.width, data.height);
      }
      break;
    case "pixelRatio":
      ratio = data.ratio;
      for (const slot of slots.values()) {
        if (!slot.entry) continue;
        if (slot.entry.show) fit(slot.entry.canvas);
        slot.entry.map.set_pixel_ratio(data.ratio);
      }
      break;
    case "ensureTileWorkers":
      void ensureTileWorkers?.();
      break;
    case "ping":
    case "start":
      break;
  }
}

async function run(start: StartPreviews) {
  const {
    default: init,
    WebMap,
    mlnWebStopPump,
    mlnWebConfigureTileWorkers,
    mlnWebEnsureTileWorkers,
  } = await bindings;
  await init({ module_or_path: start.module });
  stopPump = mlnWebStopPump;
  ensureTileWorkers = () => mlnWebEnsureTileWorkers();
  // Nested tile workers communicate directly over Worker.postMessage.
  mlnWebConfigureTileWorkers(
    start.tileWorkers,
    () => {
      const worker = webgl2
        ? new Worker(new URL("./worker-webgl.ts", import.meta.url), {
            type: "module",
          })
        : new Worker(new URL("./worker.ts", import.meta.url), {
            type: "module",
          });
      worker.addEventListener(
        "message",
        ({ data }: MessageEvent<FromTileWorker>) => {
          if (typeof data === "object" && data !== null && "fatal" in data) {
            fatal(data.fatal);
          }
        },
      );
      return worker;
    },
    1 << 20, // Each preview has its own cache in each shared worker.
  );

  // A style's font faces are shaped by a second module, which the instance
  // loads the first time a style declares them.
  const loadShaper = async () => {
    const shaper = await import("./pkg/mln_web_shaper.js");
    await shaper.default();
    return shaper;
  };

  size = [start.width, start.height];
  ratio = start.ratio;
  currentProjection = start.projection;
  fallbackFontFaces = start.fallbackFontFaces;
  localIdeographs = start.localIdeographs;

  createPreview = async (preview: Preview, slot: PreviewSlot) => {
    const { id, canvas, style, terrain } = preview;
    const show = shared ? canvas.getContext("bitmaprenderer") : null;
    if (show) fit(canvas);

    let map: WebMap;
    try {
      map = await WebMap.create(
        shared ?? canvas,
        size[0],
        size[1],
        ratio,
        loadShaper,
        fallbackFontFaces,
        localIdeographs,
      );
    } catch (error) {
      if (stopped || slots.get(id) !== slot) return;
      slots.delete(id);
      throw error;
    }

    if (stopped || slots.get(id) !== slot) {
      try {
        map.free();
      } catch {
        // Ignore teardown errors on already-stopped worker.
      }
      return;
    }

    guard(() => {
      const terrainJson =
        terrain === undefined ? undefined : JSON.stringify(terrain);
      if ("url" in style) map.set_style_url(style.url, terrainJson);
      else map.set_style_json(style.json, terrainJson);
      map.set_projection(currentProjection ?? undefined);
      map.jump_to(...slot.camera);
      slot.entry = {
        map,
        show,
        canvas,
        shownCamera: slot.camera,
      };
    });
  };

  // Only visible previews update cameras and render frames.
  function frame() {
    guard(() => {
      const now = performance.now();
      for (const slot of slots.values()) {
        const entry = slot.entry;
        if (!entry || !slot.visible) continue;
        if (!sameCamera(slot.camera, entry.shownCamera)) {
          entry.map.jump_to(...slot.camera);
          entry.shownCamera = slot.camera;
        }
        if (entry.map.frame(now) && shared && entry.show) {
          entry.show.transferFromImageBitmap(shared.transferToImageBitmap());
        }
      }
    });
    if (!stopped) requestAnimationFrame(frame);
  }
  requestAnimationFrame(frame);

  const waiting = early ?? [];
  early = null;
  guard(() => {
    for (const data of waiting) handle(data);
  });
}
