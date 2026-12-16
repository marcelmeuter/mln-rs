// Live Web Worker map previews for the Styles tab. Starts when the Styles tab
// mounts, attaches visible style cards lazily via IntersectionObserver, pauses
// off-screen cards, and terminates immediately on unmount so closed tabs hold
// zero GPU or worker memory.

import type {
  Backend,
  Camera,
  FromPreviews,
  ProjectionType,
  ToPreviews,
} from "./protocol.ts";
import { type Style, styleId } from "./styles.ts";
import { watchWorkers } from "./workers.ts";

export interface PreviewSessionOptions {
  backend: Backend;
  module: Promise<WebAssembly.Module>;
  tileWorkers: number;
  width: number;
  height: number;
  ratio: number;
  camera: Camera;
  currentStyleId: string;
  mapSize: [number, number];
  projection: ProjectionType | null;
  fallbackFontFaces: string | null;
  localIdeographs: boolean;
}

export interface PreviewSession {
  /** Transfers `canvas` to the preview worker and starts rendering `style`. */
  attach(style: Style, canvas: HTMLCanvasElement): void;
  /** Pauses or resumes rendering for an already-attached preview card. */
  setVisible(id: string, visible: boolean): void;
  /** Detaches and frees the preview map for `id` (e.g. on card unmount). */
  detach(id: string): void;
  setCamera(
    camera: Camera,
    currentStyleId: string,
    mapSize: [number, number],
  ): void;
  setProjection(projection: ProjectionType | null): void;
  setRatio(ratio: number): void;
  stop(): void;
}

function previewCameraFor(
  style: Style,
  camera: Camera,
  currentStyleId: string,
  mapSize: [number, number],
  width: number,
  height: number,
): Camera {
  const [lat, lon, zoom, bearing, pitch] = camera;
  const smaller = Math.max(
    mapSize[0] / Math.max(1, width),
    mapSize[1] / Math.max(1, height),
    1,
  );
  const own = styleId(style) === currentStyleId ? undefined : style.camera;
  const [centerLat, centerLon, centerZoom] = own
    ? [own.center[1], own.center[0], own.zoom]
    : [lat, lon, zoom];
  return [
    centerLat,
    centerLon,
    Math.max(0, centerZoom - Math.log2(smaller)),
    bearing,
    pitch,
  ];
}

export function startPreviewSession(
  options: PreviewSessionOptions,
): PreviewSession {
  const { backend, width, height } = options;
  let stopped = false;
  let ratio = options.ratio;
  let camera = options.camera;
  let currentStyleId = options.currentStyleId;
  let mapSize = options.mapSize;
  let projection = options.projection;

  const attached = new Map<string, { style: Style; visible: boolean }>();
  const transferred = new WeakSet<HTMLCanvasElement>();

  const worker =
    backend === "webgl2"
      ? new Worker(new URL("./preview-worker.ts", import.meta.url), {
          type: "module",
          name: "webgl2",
        })
      : new Worker(new URL("./preview-worker.ts", import.meta.url), {
          type: "module",
        });

  const post = (message: ToPreviews, transfer: Transferable[] = []) => {
    if (!stopped) worker.postMessage(message, transfer);
  };

  let started = false;

  const stop = () => {
    if (stopped) return;
    stopped = true;
    unwatch();
    attached.clear();
    worker.terminate();
  };

  const unwatch = watchWorkers({
    owner: worker,
    isActive: () => started && !stopped,
    onOwnerLost: stop,
    onEnsureTileWorkers: () => post({ type: "ensureTileWorkers" }),
  });

  const cameraFor = (style: Style) =>
    previewCameraFor(style, camera, currentStyleId, mapSize, width, height);

  worker.onmessage = ({ data }: MessageEvent<FromPreviews>) => {
    if (data.type === "pong") return;
    console.error(`style previews stopped: ${data.message}`);
    stop();
  };

  void options.module.then(
    (module) => {
      if (stopped) return;
      started = true;
      post({
        type: "start",
        module,
        tileWorkers: options.tileWorkers,
        width,
        height,
        ratio,
        projection,
        fallbackFontFaces: options.fallbackFontFaces,
        localIdeographs: options.localIdeographs,
      });
    },
    () => {},
  );

  return {
    attach(style, canvas) {
      if (stopped) return;
      const id = styleId(style);
      if (attached.has(id) || transferred.has(canvas)) return;
      transferred.add(canvas);
      attached.set(id, { style, visible: true });
      const offscreen = canvas.transferControlToOffscreen();
      post(
        {
          type: "add",
          preview: {
            id,
            canvas: offscreen,
            style: style.source,
            terrain: style.terrain,
            camera: cameraFor(style),
          },
        },
        [offscreen],
      );
    },
    setVisible(id, visible) {
      const entry = attached.get(id);
      if (!entry || entry.visible === visible) return;
      entry.visible = visible;
      post({ type: "visibility", id, visible });
      if (visible) {
        post({ type: "cameras", cameras: { [id]: cameraFor(entry.style) } });
      }
    },
    detach(id) {
      if (!attached.delete(id)) return;
      post({ type: "remove", id });
    },
    setCamera(nextCamera, nextStyleId, nextMapSize) {
      camera = nextCamera;
      currentStyleId = nextStyleId;
      mapSize = nextMapSize;
      if (attached.size === 0) return;
      const cameras: Record<string, Camera> = {};
      for (const [id, entry] of attached) {
        cameras[id] = cameraFor(entry.style);
      }
      post({ type: "cameras", cameras });
    },
    setProjection(nextProjection) {
      projection = nextProjection;
      post({ type: "projection", projection });
    },
    setRatio(nextRatio) {
      ratio = nextRatio;
      post({ type: "pixelRatio", ratio });
    },
    stop,
  };
}
