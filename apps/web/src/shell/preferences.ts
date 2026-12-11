import { keptStorage, restoreKept, type KeptEngine } from "./kept-preferences.ts";

export type PreferenceStorage = Pick<Storage, "getItem" | "setItem">;

export function harmlessStorage(open: () => PreferenceStorage): PreferenceStorage {
  const unsaved = new Map<string, string>();
  return {
    getItem: (key) => {
      const kept = unsaved.get(key);
      if (kept !== undefined) return kept;
      try {
        return open().getItem(key);
      } catch (error) {
        if (error instanceof DOMException) return null;
        throw error;
      }
    },
    setItem: (key, value) => {
      try {
        open().setItem(key, value);
        unsaved.delete(key);
      } catch (error) {
        if (!(error instanceof DOMException)) throw error;
        unsaved.set(key, value);
      }
    },
  };
}

const LOCAL = harmlessStorage(() => localStorage);
let current: PreferenceStorage = LOCAL;

export const PREFERENCES: PreferenceStorage = {
  getItem: (key) => current.getItem(key),
  setItem: (key, value) => current.setItem(key, value),
};

export async function keepPreferencesInEngine(engine: KeptEngine): Promise<void> {
  await restoreKept(engine, LOCAL).catch((error: unknown) => console.warn(error));
  current = keptStorage(LOCAL, engine);
}
