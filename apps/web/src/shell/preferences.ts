export type PreferenceStorage = Pick<Storage, "getItem" | "setItem">;

export function harmlessStorage(open: () => PreferenceStorage): PreferenceStorage {
  return {
    getItem: (key) => {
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
      } catch (error) {
        if (!(error instanceof DOMException)) throw error;
      }
    },
  };
}

export const PREFERENCES = harmlessStorage(() => localStorage);
