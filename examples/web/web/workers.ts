// Liveness checks for the page's Web Workers (map-worker.ts and
// preview-worker.ts) on `document` `visibilitychange` returning to `visible`,
// recovering from silent iOS Safari background preemption without using any
// shipped `MessagePort`s.

let nextPingId = 1;

/**
 * Pings a Web Worker directly over `Worker.postMessage` and resolves `false`
 * only on silence (e.g., after iOS Safari preempts background workers).
 */
export function pingWorker(worker: Worker, timeoutMs = 500): Promise<boolean> {
  const id = nextPingId++;
  return new Promise((resolve) => {
    let settled = false;
    const finish = (alive: boolean) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      worker.removeEventListener("message", onMessage);
      resolve(alive);
    };
    const onMessage = ({ data }: MessageEvent<unknown>) => {
      if (
        typeof data === "object" &&
        data !== null &&
        "type" in data &&
        data.type === "pong" &&
        "id" in data &&
        data.id === id
      ) {
        finish(true);
      }
    };
    const timer = setTimeout(() => finish(false), timeoutMs);
    worker.addEventListener("message", onMessage);
    try {
      worker.postMessage({ type: "ping", id });
    } catch {
      finish(false);
    }
  });
}

/**
 * Watches `document` `visibilitychange` for an owner Web Worker, invoking
 * `onOwnerLost` if the owner worker itself was terminated and otherwise asking
 * it to verify its nested tile workers. Returns an unsubscribe function.
 */
export function watchWorkers(options: {
  owner: Worker;
  isActive: () => boolean;
  onOwnerLost: () => void;
  onEnsureTileWorkers: () => void;
}): () => void {
  let generation = 0;
  const check = () => {
    if (!options.isActive()) return;
    const gen = ++generation;
    const current = () =>
      gen === generation &&
      options.isActive() &&
      document.visibilityState === "visible";
    void (async () => {
      const ownerAlive = await pingWorker(options.owner);
      if (!current()) return;
      if (!ownerAlive) {
        // Confirm with a longer timeout before reloading/stopping in case a
        // live owner was busy rendering a heavy frame on foreground resume.
        const confirmed = await pingWorker(options.owner, 1500);
        if (!current()) return;
        if (!confirmed) {
          options.onOwnerLost();
          return;
        }
      }
      options.onEnsureTileWorkers();
    })();
  };
  const onVisibilityChange = () => {
    if (document.visibilityState === "visible") check();
    else generation++;
  };
  document.addEventListener("visibilitychange", onVisibilityChange);
  return () =>
    document.removeEventListener("visibilitychange", onVisibilityChange);
}
