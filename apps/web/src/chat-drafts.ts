import type { PreferenceStorage } from "./shell/preferences.ts";

export const DRAFT_STORAGE_KEY = "goblins-drafts";
export const STORED_DRAFT_COUNT = 30;
export const STORED_DRAFT_LENGTH = 10_000;

type StoredDraft = readonly [chatId: string, text: string];

function isStoredDraft(value: unknown): value is StoredDraft {
  return Array.isArray(value) && value.length === 2 && typeof value[0] === "string" && typeof value[1] === "string";
}

function readStoredDrafts(storage: PreferenceStorage): StoredDraft[] {
  const serialized = storage.getItem(DRAFT_STORAGE_KEY);
  if (!serialized) return [];
  let value: unknown;
  try {
    value = JSON.parse(serialized);
  } catch {
    return [];
  }
  return Array.isArray(value) && value.every(isStoredDraft) ? value : [];
}

function storeDraft(storage: PreferenceStorage, chatId: string, text: string): void {
  const others = readStoredDrafts(storage).filter(([storedId]) => storedId !== chatId);
  const newestLast = text ? [...others, [chatId, text.slice(0, STORED_DRAFT_LENGTH)] as const] : others;
  storage.setItem(DRAFT_STORAGE_KEY, JSON.stringify(newestLast.slice(-STORED_DRAFT_COUNT)));
}

/** Unsent text per conversation. It outlives the view that shows it and, on this
 * device, a reload: a draft survives closing a tile, moving to the chat, or reloading. */
export function createDraftStore(storage: PreferenceStorage) {
  const drafts = new Map<string, string>(readStoredDrafts(storage));
  const listeners = new Set<() => void>();
  return {
    read(chatId: string): string {
      return drafts.get(chatId) ?? "";
    },
    write(chatId: string, text: string): void {
      if (text) drafts.set(chatId, text);
      else drafts.delete(chatId);
      storeDraft(storage, chatId, text);
      for (const listener of listeners) listener();
    },
    subscribe(listener: () => void): () => void {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
  };
}

export type DraftStore = ReturnType<typeof createDraftStore>;
