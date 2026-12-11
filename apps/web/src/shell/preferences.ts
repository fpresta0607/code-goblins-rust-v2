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

export const PREFERENCES = harmlessStorage(() => localStorage);
