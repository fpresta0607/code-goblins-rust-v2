import { openKeptPreferences, type KeptEngine, type KeptPreferences } from "./kept-preferences.ts";

export type PreferenceStorage = {
  getItem: (key: string) => string | null;
  setItem: (key: string, value: string, changedChat?: string) => void;
};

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
let kept: KeptPreferences | null = null;

function forgetLocal(key: string): void {
  try {
    localStorage.removeItem(key);
  } catch (error) {
    if (!(error instanceof DOMException)) throw error;
  }
}

export const PREFERENCES: PreferenceStorage = {
  getItem: (key) => current.getItem(key),
  setItem: (key, value, changedChat) => current.setItem(key, value, changedChat),
};

export async function keepPreferencesInEngine(engine: KeptEngine): Promise<void> {
  kept = await openKeptPreferences(engine, LOCAL, forgetLocal);
  current = kept.storage;
  window.addEventListener("pagehide", kept.unload);
}

export const unsavedPreferences = {
  flush: async () => {
    await kept?.flush();
    return !kept?.isUnsaved();
  },
  generation: () => kept?.generation() ?? 0,
  conflict: () => kept?.conflict(),
  resolve: (choice: NonNullable<ReturnType<KeptPreferences["conflict"]>>, useMine: boolean) => kept?.resolve(choice, useMine),
  isUnsaved: () => kept?.isUnsaved() ?? false,
  subscribe: (listener: () => void) => kept?.subscribe(listener) ?? (() => {}),
};
