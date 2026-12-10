import { failureMessage, loadableFromError } from "./ui/loadable.ts";
import type { PreferenceStorage } from "./shell/preferences.ts";

export const ATTACHMENT_STORAGE_KEY = "goblins-draft-attachments";
export const MAX_ATTACHMENTS = 8;
export const MAX_FILE_BYTES = 20 * 1024 * 1024;
export const LONG_PASTE_BYTES = 8 * 1024;
export const PASTED_FILE_NAME = "pasted.txt";
const STORED_CHAT_COUNT = 30;
const KINDS = ["image", "text", "file"] as const;

export type AttachmentKind = (typeof KINDS)[number];
export type StoredAttachment = { id: string; name: string; kind: AttachmentKind; bytes: number };
export type DraftAttachment = { key: string; id: string | null; name: string; kind: AttachmentKind | null; bytes: number };
export type AttachmentNotice = { text: string; tone: "muted" | "danger" };

type StoredChat = readonly [chatId: string, attachments: readonly StoredAttachment[]];

const NO_ROWS: readonly DraftAttachment[] = [];

function isStoredAttachment(value: unknown): value is StoredAttachment {
  if (typeof value !== "object" || value === null) return false;
  const { id, name, kind, bytes } = value as Record<string, unknown>;
  return typeof id === "string" && typeof name === "string" && typeof bytes === "number" && KINDS.some((known) => known === kind);
}

function isStoredChat(value: unknown): value is StoredChat {
  return Array.isArray(value) && value.length === 2 && typeof value[0] === "string" && Array.isArray(value[1]) && value[1].every(isStoredAttachment);
}

function readStored(storage: PreferenceStorage): StoredChat[] {
  const serialized = storage.getItem(ATTACHMENT_STORAGE_KEY);
  if (!serialized) return [];
  let value: unknown;
  try {
    value = JSON.parse(serialized);
  } catch {
    return [];
  }
  return Array.isArray(value) && value.every(isStoredChat) ? value : [];
}

function ready(rows: readonly DraftAttachment[]): StoredAttachment[] {
  return rows.flatMap(({ id, name, kind, bytes }) => (id !== null && kind !== null ? [{ id, name, kind, bytes }] : []));
}

export function createAttachmentStore(storage: PreferenceStorage) {
  const chats = new Map<string, readonly DraftAttachment[]>(readStored(storage).map(([chatId, attachments]) => [chatId, attachments.map((attachment) => ({ key: attachment.id, ...attachment }))]));
  const listeners = new Set<() => void>();
  let isServed = true;
  const write = (chatId: string, rows: readonly DraftAttachment[]) => {
    chats.delete(chatId);
    if (rows.length > 0) chats.set(chatId, rows);
    const stored = [...chats].flatMap(([id, held]): StoredChat[] => (ready(held).length > 0 ? [[id, ready(held)]] : []));
    storage.setItem(ATTACHMENT_STORAGE_KEY, JSON.stringify(stored.slice(-STORED_CHAT_COUNT)));
    for (const listener of listeners) listener();
  };
  const read = (chatId: string) => chats.get(chatId) ?? NO_ROWS;
  return {
    read,
    begin(chatId: string, added: { key: string; name: string; bytes: number }): void {
      write(chatId, [...read(chatId), { ...added, id: null, kind: null }]);
    },
    settle(chatId: string, key: string, attachment: StoredAttachment): void {
      const rows = read(chatId);
      if (!rows.some((row) => row.key === key)) return;
      const isHeld = rows.some((row) => row.key !== key && row.id === attachment.id);
      write(chatId, isHeld ? rows.filter((row) => row.key !== key) : rows.map((row) => (row.key === key ? { key, ...attachment } : row)));
    },
    drop(chatId: string, key: string): void {
      write(
        chatId,
        read(chatId).filter((row) => row.key !== key),
      );
    },
    clear(chatId: string, sentIds: readonly string[]): void {
      write(
        chatId,
        read(chatId).filter((row) => row.id === null || !sentIds.includes(row.id)),
      );
    },
    isServed: () => isServed,
    markUnserved(): void {
      isServed = false;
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

export type AttachmentStore = ReturnType<typeof createAttachmentStore>;

export function readyIds(rows: readonly DraftAttachment[]): string[] | null {
  const ids = rows.flatMap((row) => (row.id === null ? [] : [row.id]));
  return ids.length === rows.length ? ids : null;
}

export function roomFor(rows: readonly DraftAttachment[], count: number): number {
  return Math.max(0, Math.min(count, MAX_ATTACHMENTS - rows.length));
}

export type FolderEntry = Pick<FileSystemEntry, "isFile" | "isDirectory" | "name" | "fullPath"> & {
  createReader?: () => { readEntries: (found: (entries: FolderEntry[]) => void, failed: (error: unknown) => void) => void };
  file?: (found: (file: File) => void, failed: (error: unknown) => void) => void;
};
type TakenItem = { kind: string; getAsFile: () => File | null; webkitGetAsEntry: () => FolderEntry | null };
export type NamedFile = { file: File; name: string };
export type FolderRead = { files: NamedFile[]; refusal: string | null };

export function takenFiles(items: ArrayLike<TakenItem>): { files: File[]; folders: FolderEntry[] } {
  const files: File[] = [];
  const folders: FolderEntry[] = [];
  for (const item of Array.from(items)) {
    if (item.kind !== "file") continue;
    const entry = item.webkitGetAsEntry();
    if (entry?.isDirectory) {
      folders.push(entry);
      continue;
    }
    const file = item.getAsFile();
    if (file) files.push(file);
  }
  return { files, folders };
}

const isPlainPart = (part: string) => part !== "" && part !== "." && part !== ".." && !part.includes("\\");

/** A dropped folder's files, each named by its path from the folder. The walk
 * stops once the folder holds more than `room` files, and a folder that names
 * anything outside itself, or holds anything that is not a plain file or
 * folder, is refused whole. */
export async function folderFiles(folder: FolderEntry, room: number): Promise<FolderRead> {
  const refused = (refusal: string): FolderRead => ({ files: [], refusal });
  const files: NamedFile[] = [];
  const folders = [folder];
  for (let index = 0; index < folders.length; index++) {
    const reader = folders[index].createReader?.();
    if (!reader) return refused("the folder could not be read");
    for (;;) {
      const batch = await new Promise<FolderEntry[]>((found, failed) => reader.readEntries(found, failed));
      if (batch.length === 0) break;
      for (const entry of batch) {
        const inside = entry.fullPath.startsWith(`${folder.fullPath}/`) ? entry.fullPath.slice(folder.fullPath.length + 1) : "";
        if (!inside.split("/").every(isPlainPart)) return refused("a folder's files must stay inside it");
        if (entry.isDirectory) folders.push(entry);
        else if (entry.isFile && entry.file) {
          if (files.length === room) return refused(`only ${room} more files fit, and the folder holds more`);
          const read = entry.file;
          const file = await new Promise<File>((found, failed) => read(found, failed));
          if (file.size > MAX_FILE_BYTES) return refused("a file is at most 20 MiB");
          files.push({ file, name: `${folder.name}/${inside}` });
        } else return refused("the folder holds a link or something else that is not a file");
      }
    }
  }
  return files.length === 0 ? refused("the folder holds no files") : { files, refusal: null };
}

export function takable<Item extends { size: number }>(files: readonly Item[]): { files: Item[]; notice: AttachmentNotice | null } {
  const small = files.filter((file) => file.size <= MAX_FILE_BYTES);
  return { files: small, notice: small.length < files.length ? { text: "Not added: a file is at most 20 MiB", tone: "danger" } : null };
}

export function isLongPaste(text: string): boolean {
  return new TextEncoder().encode(text).byteLength > LONG_PASTE_BYTES;
}

export function isUnserved(error: unknown): boolean {
  return loadableFromError(error).status === "unavailable";
}

export function fileNameHeader(name: string): string | null {
  const bytes = new TextEncoder().encode(name);
  if (bytes.some((byte) => byte < 0x20 || byte === 0x7f)) return null;
  return Array.from(bytes, (byte) => String.fromCharCode(byte)).join("");
}

export function attachmentNotice(error: unknown): AttachmentNotice {
  if (isUnserved(error)) return { text: "Attachments are not reported yet", tone: "muted" };
  return { text: `Not added: ${failureMessage(error)}`, tone: "danger" };
}

export type PasteAction = "attach" | "keep-as-file" | "leave";

export function pasteAction({ fileCount, text, hasMarkup }: { fileCount: number; text: string; hasMarkup: boolean }): PasteAction {
  const isFormattedText = hasMarkup && text !== "";
  if (fileCount > 0 && !isFormattedText) return "attach";
  return isLongPaste(text) ? "keep-as-file" : "leave";
}
