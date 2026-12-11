import { z } from "zod";
import type { PreferenceStorage } from "./preferences";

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

export async function restoreKept(engine: KeptEngine, storage: PreferenceStorage): Promise<void> {
  for (const [key, value] of Object.entries(await engine.read())) storage.setItem(key, value);
}

export function keptStorage(local: PreferenceStorage, engine: KeptEngine): PreferenceStorage {
  const waiting = new Map<string, string>();
  const sending = new Set<string>();
  const send = (key: string) => {
    const value = waiting.get(key);
    if (value === undefined || sending.has(key)) return;
    waiting.delete(key);
    sending.add(key);
    engine
      .keep(key, value)
      .then(
        () => {
          sending.delete(key);
          send(key);
        },
        () => {
          sending.delete(key);
          if (!waiting.has(key)) waiting.set(key, value);
        },
      );
  };
  return {
    getItem: (key) => local.getItem(key),
    setItem: (key, value) => {
      local.setItem(key, value);
      waiting.set(key, value);
      send(key);
    },
  };
}
