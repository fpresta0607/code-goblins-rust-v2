import { COMMAND_MARK } from "./shell-command.ts";
import type { PreferenceStorage } from "./shell/preferences.ts";

export const DRAFT_STORAGE_KEY = "goblins-drafts";
export const EDIT_STORAGE_KEY = "goblins-queued-edits";
export const STORED_DRAFT_COUNT = 30;
export const STORED_DRAFT_LENGTH = 10_000;

type StoredDraft = readonly [chatId: string, text: string];

export type QueuedEdit = { text: string; revision: number };
type StoredEdit = readonly [chatId: string, messageId: string, text: string, revision: number];

const NO_EDITS: ReadonlyMap<string, QueuedEdit> = new Map();

export type DraftSource = "mark" | "typed" | "inserted";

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

function isStoredEdit(value: unknown): value is StoredEdit {
  return Array.isArray(value) && value.length === 4 && typeof value[0] === "string" && typeof value[1] === "string" && typeof value[2] === "string" && Number.isInteger(value[3]);
}

function readStoredEdits(storage: PreferenceStorage): StoredEdit[] {
  const serialized = storage.getItem(EDIT_STORAGE_KEY);
  if (!serialized) return [];
  let value: unknown;
  try {
    value = JSON.parse(serialized);
  } catch {
    return [];
  }
  return Array.isArray(value) && value.every(isStoredEdit) ? value : [];
}

function storeDraft(storage: PreferenceStorage, chatId: string, text: string): void {
  const others = readStoredDrafts(storage).filter(([storedId]) => storedId !== chatId);
  const newestLast = text ? [...others, [chatId, text.slice(0, STORED_DRAFT_LENGTH)] as const] : others;
  storage.setItem(DRAFT_STORAGE_KEY, JSON.stringify(newestLast.slice(-STORED_DRAFT_COUNT)), chatId);
}

/** Unsent text per conversation. It outlives the view that shows it and, on this
 * device, a reload: a draft survives closing a tile, moving to the chat, or reloading. */
export function createDraftStore(storage: PreferenceStorage) {
  const drafts = new Map<string, string>(readStoredDrafts(storage));
  const commands = new Set<string>();
  const listeners = new Set<() => void>();
  const edits = new Map<string, ReadonlyMap<string, QueuedEdit>>();
  for (const [chatId, messageId, text, revision] of readStoredEdits(storage)) {
    edits.set(chatId, new Map(edits.get(chatId)).set(messageId, { text, revision }));
  }
  const notify = () => {
    for (const listener of listeners) listener();
  };
  return {
    read(chatId: string): string {
      return drafts.get(chatId) ?? "";
    },
    isCommand(chatId: string): boolean {
      return commands.has(chatId);
    },
    write(chatId: string, text: string, source: DraftSource = "inserted"): void {
      const keepsCommand = commands.has(chatId) && (source === "typed" || text === drafts.get(chatId));
      if (text.startsWith(COMMAND_MARK) && (source === "mark" || keepsCommand)) commands.add(chatId);
      else commands.delete(chatId);
      if (text) drafts.set(chatId, text);
      else drafts.delete(chatId);
      storeDraft(storage, chatId, text);
      notify();
    },
    readEdits(chatId: string): ReadonlyMap<string, QueuedEdit> {
      return edits.get(chatId) ?? NO_EDITS;
    },
    writeEdit(chatId: string, messageId: string, edit: QueuedEdit | null): void {
      const stored = readStoredEdits(storage);
      const chatEdits = new Map<string, QueuedEdit>();
      for (const [id, message, text, revision] of stored) {
        if (id === chatId) chatEdits.set(message, { text, revision });
      }
      if (edit) chatEdits.set(messageId, { text: edit.text.slice(0, STORED_DRAFT_LENGTH), revision: edit.revision });
      else chatEdits.delete(messageId);
      edits.delete(chatId);
      if (chatEdits.size > 0) edits.set(chatId, chatEdits);
      const others = stored.filter(([id]) => id !== chatId);
      for (const [message, { text, revision }] of chatEdits) others.push([chatId, message, text, revision]);
      storage.setItem(EDIT_STORAGE_KEY, JSON.stringify(others.slice(-STORED_DRAFT_COUNT)), chatId);
      notify();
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
