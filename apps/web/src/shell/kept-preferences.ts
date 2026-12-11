import { z } from "zod";
import type { PreferenceStorage } from "./preferences";

/* Browser storage belongs to one origin, and the engine listens on a new port at each start.
   So every preference Home writes, drafts and the tile layout among them, is also kept by the
   engine, and the next origin starts from what the engine kept. */

const PATH = "/v2/ui-state";
const keptSchema = z.object({ entries: z.record(z.string(), z.string()) });

export type KeptEngine = {
  read: () => Promise<Readonly<Record<string, string>>>;
  keep: (key: string, value: string) => Promise<void>;
};

export function engineKeeper(token: string, fetcher: typeof fetch = fetch): KeptEngine {
  const headers = { "X-Goblins-Token": token };
  return {
    read: async () => {
      const response = await fetcher(PATH, { cache: "no-store", redirect: "error", headers });
      if (!response.ok) throw new Error(`Home state was not read (${response.status})`);
      return keptSchema.parse(await response.json()).entries;
    },
    keep: async (key, value) => {
      const response = await fetcher(PATH, {
        method: "PUT",
        cache: "no-store",
        redirect: "error",
        headers: { ...headers, "Content-Type": "application/json" },
        body: JSON.stringify({ key, value }),
      });
      if (!response.ok) throw new Error(`Home state was not kept (${response.status})`);
    },
  };
}

/** Puts what the engine kept into this origin's storage before Home first reads it. */
export async function restoreKept(engine: KeptEngine, storage: PreferenceStorage): Promise<void> {
  for (const [key, value] of Object.entries(await engine.read())) storage.setItem(key, value);
}

type Timers = { set: (run: () => void, ms: number) => unknown; clear: (handle: unknown) => void };

const WINDOW_TIMERS: Timers = {
  set: (run, ms) => window.setTimeout(run, ms),
  clear: (handle) => window.clearTimeout(handle as number),
};

export const KEEP_DELAY_MS = 400;

/** Writes go to this origin's storage at once and to the engine after a pause in typing.
    A write the engine refused is sent again with the next one, so the newest value wins. */
export function keptStorage(local: PreferenceStorage, engine: KeptEngine, timers: Timers = WINDOW_TIMERS) {
  const waiting = new Map<string, string>();
  let timer: unknown = null;
  const flush = () => {
    timer = null;
    const sending = [...waiting];
    waiting.clear();
    for (const [key, value] of sending) {
      engine.keep(key, value).catch(() => {
        if (!waiting.has(key)) waiting.set(key, value);
      });
    }
  };
  return {
    getItem: (key: string) => local.getItem(key),
    setItem: (key: string, value: string) => {
      local.setItem(key, value);
      waiting.set(key, value);
      if (timer !== null) timers.clear(timer);
      timer = timers.set(flush, KEEP_DELAY_MS);
    },
    flush,
  };
}
