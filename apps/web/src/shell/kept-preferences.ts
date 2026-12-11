import { z } from "zod";
import { ATTACHMENT_STORAGE_KEY } from "../chat-attachments.ts";
import { DRAFT_STORAGE_KEY, EDIT_STORAGE_KEY } from "../chat-drafts.ts";
import type { PreferenceStorage } from "./preferences.ts";

const PATH = "/v2/ui-state";
const PRIVATE_KEYS: ReadonlySet<string> = new Set([DRAFT_STORAGE_KEY, EDIT_STORAGE_KEY, ATTACHMENT_STORAGE_KEY]);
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

export type KeptPreferences = {
  storage: PreferenceStorage;
  isUnsaved: () => boolean;
  subscribe: (listener: () => void) => () => void;
};

export async function openKeptPreferences(engine: KeptEngine, local: PreferenceStorage, forget: (key: string) => void): Promise<KeptPreferences> {
  const memory = new Map<string, string>();
  const waiting = new Map<string, string>();
  const sending = new Set<string>();
  const unsaved = new Set<string>();
  const listeners = new Set<() => void>();
  const setUnsaved = (key: string, isUnsaved: boolean) => {
    if (isUnsaved === unsaved.has(key)) return;
    if (isUnsaved) unsaved.add(key);
    else unsaved.delete(key);
    for (const listener of listeners) listener();
  };

  const send = (key: string) => {
    const value = waiting.get(key);
    if (value === undefined || sending.has(key)) return;
    waiting.delete(key);
    sending.add(key);
    engine.keep(key, value).then(
      () => {
        sending.delete(key);
        setUnsaved(key, false);
        send(key);
      },
      () => {
        sending.delete(key);
        if (!waiting.has(key)) waiting.set(key, value);
        setUnsaved(key, true);
      },
    );
  };

  let entries: Readonly<Record<string, string>> = {};
  let isRead = true;
  try {
    entries = await engine.read();
  } catch (error) {
    isRead = false;
    console.warn(error);
  }
  for (const [key, value] of Object.entries(entries)) {
    if (PRIVATE_KEYS.has(key)) memory.set(key, value);
    else local.setItem(key, value);
  }
  for (const key of PRIVATE_KEYS) {
    const legacy = local.getItem(key);
    if (legacy === null) continue;
    if (!isRead) {
      memory.set(key, legacy);
    } else if (entries[key] !== undefined) {
      forget(key);
    } else {
      memory.set(key, legacy);
      try {
        await engine.keep(key, legacy);
        forget(key);
      } catch (error) {
        console.warn(error);
        setUnsaved(key, true);
      }
    }
  }

  return {
    storage: {
      getItem: (key) => (PRIVATE_KEYS.has(key) ? (memory.get(key) ?? null) : local.getItem(key)),
      setItem: (key, value) => {
        if (PRIVATE_KEYS.has(key)) memory.set(key, value);
        else local.setItem(key, value);
        waiting.set(key, value);
        send(key);
      },
    },
    isUnsaved: () => unsaved.size > 0,
    subscribe: (listener) => {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
  };
}
