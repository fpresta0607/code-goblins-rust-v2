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
const chatRows = z.array(z.tuple([z.string()]).rest(z.unknown()));
const perChatSchema = z.object({ at: z.number(), entries: chatRows });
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
  flush: () => Promise<void>;
};

const chatKeyPart = (chat: string) => [...chat].map((character) => (/[A-Za-z0-9-]/.test(character) ? character : `_${character.charCodeAt(0).toString(16).padStart(4, "0")}`)).join("");

function chatsOf(value: string): Map<string, z.infer<typeof chatRows>> | null {
  let parsed: unknown;
  try {
    parsed = JSON.parse(value);
  } catch {
    return null;
  }
  const rows = chatRows.safeParse(parsed);
  if (!rows.success) return null;
  const grouped = new Map<string, z.infer<typeof chatRows>>();
  for (const entry of rows.data) grouped.set(entry[0], [...(grouped.get(entry[0]) ?? []), entry]);
  return grouped;
}

export async function openKeptPreferences(engine: KeptEngine, local: PreferenceStorage, forget: (key: string) => void): Promise<KeptPreferences> {
  const memory = new Map<string, string>();
  const waiting = new Map<string, string>();
  const sending = new Map<string, Promise<void>>();
  const final = new Set<string>();
  const legacyEngineKeys = new Set<string>();
  const migrating = new Map<string, Set<string>>();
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

  const keepNow = async (key: string, value: string, isFinal = false) => {
    if (!isWithinKeptBytes(value)) throw new Error("Home entry is too large");
    if (key.length > PER_CHAT_KEY_BYTES) {
      const kind = kindOfKey(key);
      if (!kind) throw new Error("Home key is too long");
      const digest = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(key));
      key = kind.prefix + "." + Array.from(new Uint8Array(digest, 0, 24), (byte) => byte.toString(16).padStart(2, "0")).join("");
    }
    await engine.keep(key, value, isFinal);
  };

  const chatKey = (prefix: string, chat: string) => `${prefix}${chatKeyPart(chat)}`;
  const acknowledge = (key: string) => {
    const kind = kindOfKey(key);
    if (!kind) return;
    const pending = migrating.get(kind.whole);
    if (!pending?.delete(key)) return;
    const legacy = local.getItem(kind.whole);
    const remaining = legacy === null ? null : chatsOf(legacy);
    if (!remaining) return;
    for (const chat of remaining.keys()) {
      if (chatKey(kind.prefix, chat) === key) remaining.delete(chat);
    }
    if (remaining.size === 0) forget(kind.whole);
    else local.setItem(kind.whole, JSON.stringify([...remaining.values()].flat()));
  };

  const send = (key: string): Promise<void> => {
    const active = sending.get(key);
    if (active) return active;
    const value = waiting.get(key);
    if (value === undefined) return Promise.resolve();
    waiting.delete(key);
    const isFinal = final.delete(key);
    const sent = keepNow(key, value, isFinal).then(
      () => {
        sending.delete(key);
        setUnsaved(key, false);
        acknowledge(key);
        const kind = kindOfKey(key);
        if (kind && !isFinal) {
          for (const other of migrating.get(kind.whole) ?? []) {
            if (other !== key && waiting.has(other)) void send(other);
          }
        }
        if (kind && migrating.get(kind.whole)?.size === 0 && legacyEngineKeys.delete(kind.whole)) {
          queue(kind.whole, "");
        }
        return send(key);
      },
      () => {
        sending.delete(key);
        setUnsaved(key, true);
        if (waiting.has(key)) return send(key);
        waiting.set(key, value);
      },
    );
    sending.set(key, sent);
    return sent;
  };

  const queue = (key: string, value: string) => {
    waiting.set(key, value);
    void send(key);
  };
  const spread = (whole: string, prefix: string, value: string, changedChat?: string) => {
    const grouped = chatsOf(value);
    if (!grouped) return;
    const before = known.get(whole) ?? new Map<string, string>();
    for (const [chat, entries] of grouped) {
      if (changedChat !== undefined && changedChat !== chat) continue;
      const serialized = JSON.stringify(entries);
      if (before.get(chat) === serialized) continue;
      before.set(chat, serialized);
      queue(chatKey(prefix, chat), JSON.stringify({ at: Date.now(), entries }));
    }
    if (changedChat !== undefined && !grouped.has(changedChat)) {
      before.delete(changedChat);
      queue(chatKey(prefix, changedChat), "");
    }
  };

  let entries: Readonly<Record<string, string>> = {};
  let isRead = true;
  try {
    entries = await engine.read();
  } catch (error) {
    isRead = false;
    setUnsaved(PATH, true);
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
      restored.push(parsed.data);
      known.get(whole)?.set(String(parsed.data.entries[0]?.[0]), JSON.stringify(parsed.data.entries));
    }
    const ordered = restored.sort((one, other) => one.at - other.at).flatMap((chat) => chat.entries);
    const legacyKept = entries[whole];
    const legacyLocal = local.getItem(whole);
    const pending = new Set<string>();
    migrating.set(whole, pending);
    const merged = [...ordered];
    for (const legacy of [legacyKept, legacyLocal]) {
      const grouped = legacy === undefined || legacy === null ? null : chatsOf(legacy);
      if (!grouped) continue;
      for (const [chat, chatEntries] of grouped) {
        const key = chatKey(prefix, chat);
        pending.add(key);
        if (known.get(whole)?.has(chat)) {
          if (!unsaved.has(key) && isRead) acknowledge(key);
          continue;
        }
        known.get(whole)?.set(chat, JSON.stringify(chatEntries));
        merged.push(...chatEntries);
        if (!isRead) continue;
        const moved = JSON.stringify({ at: Date.now(), entries: chatEntries });
        try {
          await keepNow(key, moved);
          acknowledge(key);
        } catch (error) {
          console.warn(error);
          waiting.set(key, moved);
          setUnsaved(key, true);
        }
      }
    }
    memory.set(whole, JSON.stringify(merged));
    if (isRead && legacyLocal !== null && chatsOf(legacyLocal)?.size === 0) forget(whole);
    if (legacyKept !== undefined) {
      if (pending.size > 0) legacyEngineKeys.add(whole);
      else await engine.keep(whole, "").catch(() => setUnsaved(whole, true));
    }
  }

  return {
    storage: {
      getItem: (key) => (KINDS.some(({ whole }) => whole === key) ? (memory.get(key) ?? null) : local.getItem(key)),
      setItem: (key, value, changedChat) => {
        const kind = KINDS.find(({ whole }) => whole === key);
        if (!kind) {
          local.setItem(key, value);
          queue(key, value);
          return;
        }
        memory.set(key, value);
        spread(kind.whole, kind.prefix, value, changedChat);
      },
    },
    flush: async () => {
      for (const key of waiting.keys()) final.add(key);
      await Promise.all([...new Set([...sending.keys(), ...waiting.keys()])].map(send));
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
