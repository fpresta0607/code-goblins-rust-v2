import { z } from "zod";
import { isWithinKeptBytes } from "../kept-limits.ts";
import { ATTACHMENT_STORAGE_KEY } from "../chat-attachments.ts";
import { DRAFT_STORAGE_KEY, EDIT_STORAGE_KEY } from "../chat-drafts.ts";
import type { PreferenceStorage } from "./preferences.ts";

const PATH = "/v2/ui-state";
const PER_CHAT_KEY_BYTES = 64;
const KINDS: readonly { whole: string; prefix: string }[] = [
  { whole: DRAFT_STORAGE_KEY, prefix: "draft." },
  { whole: EDIT_STORAGE_KEY, prefix: "edits." },
  { whole: ATTACHMENT_STORAGE_KEY, prefix: "files." },
];
const perChatSchema = z.object({ at: z.number(), entries: z.array(z.array(z.unknown())) });
const keptSchema = z.object({ entries: z.record(z.string(), z.string()) });

export type KeptEngine = {
  read: () => Promise<Readonly<Record<string, string>>>;
  keep: (key: string, value: string, isFinal?: boolean) => Promise<void>;
};

export function engineKeeper(token: string, fetcher: typeof fetch = fetch): KeptEngine {
  const headers = { "X-Goblins-Token": token };
  return {
    read: async () => {
      const response = await fetcher(PATH, { cache: "no-store", redirect: "error", headers });
      if (!response.ok) throw new Error(`Home state was not read (${response.status})`);
      return keptSchema.parse(await response.json()).entries;
    },
    keep: async (key, value, isFinal = false) => {
      const response = await fetcher(PATH, {
        method: "PUT",
        keepalive: isFinal,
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
  flush: () => void;
};

const chatKeyPart = (chat: string) => [...chat].map((character) => (/[A-Za-z0-9-]/.test(character) ? character : `_${character.charCodeAt(0).toString(16).padStart(4, "0")}`)).join("");

function chatsOf(value: string): Map<string, string> | null {
  let parsed: unknown;
  try {
    parsed = JSON.parse(value);
  } catch {
    return null;
  }
  if (!Array.isArray(parsed) || !parsed.every((entry) => Array.isArray(entry) && typeof entry[0] === "string")) return null;
  const grouped = new Map<string, unknown[]>();
  for (const entry of parsed as unknown[][]) grouped.set(entry[0] as string, [...(grouped.get(entry[0] as string) ?? []), entry]);
  return new Map([...grouped].map(([chat, entries]) => [chat, JSON.stringify(entries)]));
}

export async function openKeptPreferences(engine: KeptEngine, local: PreferenceStorage, forget: (key: string) => void): Promise<KeptPreferences> {
  const memory = new Map<string, string>();
  const waiting = new Map<string, string>();
  const sending = new Set<string>();
  const unsaved = new Set<string>();
  const listeners = new Set<() => void>();
  const known = new Map(KINDS.map(({ whole }) => [whole, new Map<string, string>()]));
  const setUnsaved = (key: string, isUnsaved: boolean) => {
    if (isUnsaved === unsaved.has(key)) return;
    if (isUnsaved) unsaved.add(key);
    else unsaved.delete(key);
    for (const listener of listeners) listener();
  };
  const kindOfKey = (key: string) => KINDS.find(({ prefix }) => key.startsWith(prefix));

  const send = (key: string) => {
    const value = waiting.get(key);
    if (value === undefined || sending.has(key)) return;
    waiting.delete(key);
    if (!isWithinKeptBytes(value)) {
      setUnsaved(key, true);
      return;
    }
    sending.add(key);
    engine.keep(key, value).then(
      () => {
        sending.delete(key);
        setUnsaved(key, false);
        const kind = kindOfKey(key);
        if (kind) {
          forget(kind.whole);
          for (const other of [...waiting.keys()].filter((candidate) => candidate.startsWith(kind.prefix))) send(other);
        }
        send(key);
      },
      () => {
        sending.delete(key);
        if (!waiting.has(key)) waiting.set(key, value);
        setUnsaved(key, true);
      },
    );
  };

  const queue = (key: string, value: string) => {
    if (key.length > PER_CHAT_KEY_BYTES) {
      setUnsaved(key, true);
      return;
    }
    waiting.set(key, value);
    send(key);
  };
  const keepNow = async (key: string, value: string) => {
    if (key.length > PER_CHAT_KEY_BYTES || !isWithinKeptBytes(value)) throw new Error(`${key} is too large to keep`);
    await engine.keep(key, value);
  };
  const chatKey = (prefix: string, chat: string) => `${prefix}${chatKeyPart(chat)}`;
  const spread = (whole: string, prefix: string, value: string) => {
    const grouped = chatsOf(value);
    if (!grouped) return;
    const before = known.get(whole) ?? new Map<string, string>();
    for (const [chat, entries] of grouped) {
      if (before.get(chat) === entries) continue;
      before.set(chat, entries);
      queue(chatKey(prefix, chat), JSON.stringify({ at: Date.now(), entries: JSON.parse(entries) as unknown[] }));
    }
    for (const chat of [...before.keys()]) {
      if (grouped.has(chat)) continue;
      before.delete(chat);
      queue(chatKey(prefix, chat), "");
    }
  };

  let entries: Readonly<Record<string, string>> = {};
  let isRead = true;
  try {
    entries = await engine.read();
  } catch (error) {
    isRead = false;
    console.warn(error);
  }
  const kept = new Set(KINDS.flatMap(({ prefix }) => Object.keys(entries).filter((key) => key.startsWith(prefix))));
  for (const [key, value] of Object.entries(entries)) {
    if (!kept.has(key) && !KINDS.some(({ whole }) => whole === key)) local.setItem(key, value);
  }
  for (const { whole, prefix } of KINDS) {
    const restored: { at: number; entries: unknown[][] }[] = [];
    for (const key of [...kept].filter((candidate) => candidate.startsWith(prefix))) {
      let stored: unknown = null;
      try {
        stored = JSON.parse(entries[key] ?? "null");
      } catch {
        continue;
      }
      const parsed = perChatSchema.safeParse(stored);
      if (!parsed.success || parsed.data.entries.length === 0) continue;
      restored.push(parsed.data as { at: number; entries: unknown[][] });
      known.get(whole)?.set(String(parsed.data.entries[0]?.[0]), JSON.stringify(parsed.data.entries));
    }
    const ordered = restored.sort((one, other) => one.at - other.at).flatMap((chat) => chat.entries);
    const legacyKept = entries[whole];
    const legacyLocal = local.getItem(whole);
    const merged = [...ordered];
    for (const legacy of [legacyKept, legacyLocal]) {
      const grouped = legacy === undefined || legacy === null ? null : chatsOf(legacy);
      if (!grouped) continue;
      for (const [chat, chatEntries] of grouped) {
        if (known.get(whole)?.has(chat)) continue;
        known.get(whole)?.set(chat, chatEntries);
        merged.push(...(JSON.parse(chatEntries) as unknown[][]));
        if (!isRead) continue;
        const moved = JSON.stringify({ at: Date.now(), entries: JSON.parse(chatEntries) as unknown[] });
        try {
          await keepNow(chatKey(prefix, chat), moved);
        } catch (error) {
          console.warn(error);
          waiting.set(chatKey(prefix, chat), moved);
          setUnsaved(chatKey(prefix, chat), true);
        }
      }
    }
    memory.set(whole, JSON.stringify(merged));
    if (isRead && !unsaved.size) {
      if (legacyKept !== undefined) await engine.keep(whole, "").catch((error: unknown) => console.warn(error));
      if (legacyLocal !== null) forget(whole);
    }
  }

  return {
    storage: {
      getItem: (key) => (KINDS.some(({ whole }) => whole === key) ? (memory.get(key) ?? null) : local.getItem(key)),
      setItem: (key, value) => {
        const kind = KINDS.find(({ whole }) => whole === key);
        if (!kind) {
          local.setItem(key, value);
          queue(key, value);
          return;
        }
        memory.set(key, value);
        spread(kind.whole, kind.prefix, value);
      },
    },
    flush: () => {
      for (const [key, value] of [...waiting]) {
        waiting.delete(key);
        if (isWithinKeptBytes(value)) void engine.keep(key, value, true).catch((error: unknown) => console.warn(error));
      }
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
