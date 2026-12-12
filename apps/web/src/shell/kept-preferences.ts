import { z } from "zod";
import { boundedArray } from "../bounded-array.ts";
import { boundedRecord } from "../bounded-record.ts";
import { ownerSessionRefused } from "../owner-session.ts";
import { isWithinKeptBytes } from "../kept-limits.ts";
import { ATTACHMENT_STORAGE_KEY } from "../chat-attachments.ts";
import { DRAFT_STORAGE_KEY, EDIT_STORAGE_KEY, STORED_DRAFT_COUNT } from "../chat-drafts.ts";
import type { PreferenceStorage } from "./preferences.ts";

const PATH = "/v2/ui-state";
const PER_CHAT_KEY_BYTES = 64;
const KEEPALIVE_BYTES = 64 * 1024;
const KINDS: readonly { whole: string; prefix: string }[] = [
  { whole: DRAFT_STORAGE_KEY, prefix: "draft." },
  { whole: EDIT_STORAGE_KEY, prefix: "edits." },
  { whole: ATTACHMENT_STORAGE_KEY, prefix: "files." },
];
const MAX_ENTRIES = 256;
const chatRow = boundedArray(z.unknown(), 4, 2).pipe(z.tuple([z.string()]).rest(z.unknown()));
const chatRows = boundedArray(chatRow, STORED_DRAFT_COUNT);
const mergedChatRows = boundedArray(chatRow, (MAX_ENTRIES + 1) * STORED_DRAFT_COUNT);
const perChatSchema = z.object({ at: z.number(), entries: chatRows });
const keptSchema = z.object({ entries: boundedRecord(z.string(), MAX_ENTRIES), revisions: boundedRecord(z.string(), 10_000) });

class Conflict extends Error {
  readonly saved: string;

  constructor(saved: string) {
    super("Home changed in another window");
    this.saved = saved;
  }
}

export type Choice = { key: string; mine: string; saved: string };

export function describeCopy(value: string): string {
  if (!value) return "Deleted";
  try {
    const parsed = perChatSchema.safeParse(JSON.parse(value));
    if (parsed.success) return parsed.data.entries.map(([chat, text]) => chat + " / " + (typeof text === "string" ? text : JSON.stringify(text))).join("\n");
  } catch {
    return value;
  }
  return value;
}

export type KeptEngine = {
  read: () => Promise<Readonly<Record<string, string>>>;
  keep: (key: string, value: string, isFinal?: boolean) => Promise<void>;
};

export function engineKeeper(token: string, fetcher: typeof fetch = fetch): KeptEngine {
  const headers = { "X-Goblins-Token": token };
  const writer = crypto.randomUUID();
  const revisions = new Map<string, string>();
  let sequence = 0;
  let outstanding = 0;
  const snapshot = async () => {
    const response = await fetcher(PATH, { cache: "no-store", redirect: "error", headers, signal: AbortSignal.timeout(2500) });
    if (response.status === 403) throw new Error(ownerSessionRefused());
    if (!response.ok) throw new Error("Home state was not read");
    return keptSchema.parse(await response.json());
  };
  return {
    read: async () => {
      const state = await snapshot();
      for (const [key, revision] of Object.entries(state.revisions)) revisions.set(key, revision);
      return state.entries;
    },
    keep: async (key, value, isFinal = false) => {
      const change = { key, value, writer, sequence: ++sequence, base: revisions.get(key) ?? "" };
      const body = JSON.stringify(change);
      const bytes = isFinal ? new TextEncoder().encode(body).length : 0;
      const keepalive = isFinal && outstanding + bytes < KEEPALIVE_BYTES;
      if (keepalive) outstanding += bytes;
      let response: Response;
      try {
        response = await fetcher(PATH, {
          method: "PUT",
          keepalive,
          cache: "no-store",
          redirect: "error",
          headers: { ...headers, "Content-Type": "application/json" },
          body,
          signal: AbortSignal.timeout(5000),
        });
      } finally {
        if (keepalive) outstanding -= bytes;
      }
      if (response.status === 403) throw new Error(ownerSessionRefused());
      if (!isFinal && response.status === 409) {
        const state = await snapshot();
        revisions.set(key, state.revisions[key] ?? "");
        const saved = state.entries[key] ?? "";
        if (saved === value) return;
        throw new Conflict(saved);
      }
      if (response.ok && !isFinal) revisions.set(key, writer + ":" + change.sequence);
      if (!response.ok) throw new Error(`Home state was not kept (${response.status})`);
    },
  };
}

export type KeptPreferences = {
  storage: PreferenceStorage;
  isUnsaved: () => boolean;
  subscribe: (listener: () => void) => () => void;
  flush: () => Promise<void>;
  unload: () => void;
  conflict: () => Choice | undefined;
  resolve: (choice: Choice, useMine: boolean) => void;
  generation: () => number;
};

const chatKeyPart = (chat: string) => [...chat].map((character) => (/[A-Za-z0-9-]/.test(character) ? character : `_${character.charCodeAt(0).toString(16).padStart(4, "0")}`)).join("");

function chatsOf(value: string, schema = chatRows): Map<string, z.infer<typeof chatRows>> | null {
  let parsed: unknown;
  try {
    parsed = JSON.parse(value);
  } catch {
    return null;
  }
  const rows = schema.safeParse(parsed);
  if (!rows.success) return null;
  const grouped = new Map<string, z.infer<typeof chatRows>>();
  for (const entry of rows.data) {
    const group = grouped.get(entry[0]);
    if (group) group.push(entry);
    else grouped.set(entry[0], [entry]);
  }
  return grouped;
}

export async function openKeptPreferences(engine: KeptEngine, local: PreferenceStorage, forget: (key: string) => void): Promise<KeptPreferences> {
  const memory = new Map<string, string>();
  const waiting = new Map<string, string>();
  const sending = new Map<string, Promise<void>>();
  const inFlight = new Map<string, string>();
  const conflicts = new Map<string, Choice>();
  const hashed = new Map<string, string>();
  let generation = 0;
  const legacyEngineKeys = new Set<string>();
  const migrating = new Map<string, Set<string>>();
  const unsaved = new Set<string>();
  const listeners = new Set<() => void>();
  const known = new Map(KINDS.map(({ whole }) => [whole, new Map<string, string>()]));
  const notify = () => {
    for (const listener of listeners) listener();
  };
  const conflict = (key: string, mine: string, saved: string) => {
    conflicts.set(key, { key, mine, saved });
    unsaved.add(key);
    notify();
  };
  const setUnsaved = (key: string, isUnsaved: boolean) => {
    if (isUnsaved === unsaved.has(key)) return;
    if (isUnsaved) unsaved.add(key);
    else unsaved.delete(key);
    notify();
  };
  const kindOfKey = (key: string) => KINDS.find(({ prefix }) => key.startsWith(prefix));

  const hashKey = async (key: string) => {
    const kind = kindOfKey(key);
    if (!kind) throw new Error("Home key is too long");
    const digest = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(key));
    hashed.set(key, kind.prefix + "." + Array.from(new Uint8Array(digest, 0, 24), (byte) => byte.toString(16).padStart(2, "0")).join(""));
  };

  const keepNow = async (key: string, value: string, isFinal = false) => {
    if (!isWithinKeptBytes(value)) throw new Error("Home entry is too large");
    if (key.length > PER_CHAT_KEY_BYTES && !hashed.has(key)) await hashKey(key);
    await engine.keep(hashed.get(key) ?? key, value, isFinal);
  };

  const chatKey = (prefix: string, chat: string) => `${prefix}${chatKeyPart(chat)}`;
  const acknowledge = (key: string, removeLocal = true) => {
    const kind = kindOfKey(key);
    if (!kind) return;
    const pending = migrating.get(kind.whole);
    if (!pending?.delete(key) || !removeLocal) return;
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
    if (!isRead || conflicts.has(key)) return Promise.resolve();
    const active = sending.get(key);
    if (active) return active;
    const value = waiting.get(key);
    if (value === undefined) return Promise.resolve();
    waiting.delete(key);
    inFlight.set(key, value);
    const sent = keepNow(key, value).then(
      () => {
        sending.delete(key);
        inFlight.delete(key);
        setUnsaved(key, false);
        acknowledge(key);
        const kind = kindOfKey(key);
        if (kind) {
          for (const other of migrating.get(kind.whole) ?? []) {
            if (other !== key && waiting.has(other)) void send(other);
          }
        }
        if (kind && migrating.get(kind.whole)?.size === 0 && legacyEngineKeys.delete(kind.whole)) {
          queue(kind.whole, "");
        }
        return send(key);
      },
      (error: unknown) => {
        sending.delete(key);
        inFlight.delete(key);
        if (error instanceof Conflict) {
          conflict(key, waiting.get(key) ?? value, error.saved);
          waiting.delete(key);
          return;
        }
        setUnsaved(key, true);
        if (waiting.has(key)) return send(key);
        waiting.set(key, value);
      },
    );
    sending.set(key, sent);
    return sent;
  };

  const queue = (key: string, value: string) => {
    const choice = conflicts.get(key);
    if (choice) {
      conflict(key, value, choice.saved);
      return;
    }
    waiting.set(key, value);
    void send(key);
  };
  const spread = (whole: string, prefix: string, value: string, changedChat?: string) => {
    const grouped = chatsOf(value);
    if (!grouped) return;
    const before = known.get(whole) ?? new Map<string, string>();
    for (const chat of before.keys()) {
      const key = chatKey(prefix, chat);
      if (grouped.has(chat) || (!isRead && chat !== changedChat && !waiting.has(key))) continue;
      before.delete(chat);
      queue(key, "");
    }
    for (const [chat, entries] of grouped) {
      if (changedChat !== undefined && changedChat !== chat) continue;
      const serialized = JSON.stringify(entries);
      if (before.get(chat) === serialized) continue;
      before.set(chat, serialized);
      queue(chatKey(prefix, chat), JSON.stringify({ at: Date.now(), entries }));
    }
  };

  let entries: Readonly<Record<string, string>> = {};
  let isRead = false;
  const hydrate = async () => {
    try {
      entries = await engine.read().catch(() => engine.read());
    } catch {
      setUnsaved(PATH, true);
      return false;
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
      const keptRows = legacyKept === undefined ? null : chatsOf(legacyKept);
      const localRows = legacyLocal === null ? null : chatsOf(legacyLocal);
      if ((legacyKept !== undefined && !keptRows) || (legacyLocal !== null && !localRows)) setUnsaved(whole, true);
      const pending = new Set<string>();
      migrating.set(whole, pending);
      const merged = [...ordered];
      for (const [grouped, isLocal] of [[keptRows, false], [localRows, true]] as const) {
        if (!grouped) continue;
        for (const [chat, chatEntries] of grouped) {
          const key = chatKey(prefix, chat);
          pending.add(key);
          const existing = known.get(whole)?.get(chat);
          if (existing !== undefined) {
            if (existing !== JSON.stringify(chatEntries)) {
              conflict(key, JSON.stringify({ at: Date.now(), entries: chatEntries }), JSON.stringify({ at: 0, entries: JSON.parse(existing) }));
            } else if (!unsaved.has(key)) acknowledge(key, isLocal);
            continue;
          }
          known.get(whole)?.set(chat, JSON.stringify(chatEntries));
          merged.push(...chatEntries);
          const moved = JSON.stringify({ at: Date.now(), entries: chatEntries });
          try {
            await keepNow(key, moved);
            acknowledge(key, isLocal);
          } catch (error) {
            if (error instanceof Conflict) {
              conflict(key, moved, error.saved);
              continue;
            }
            if (!waiting.has(key)) waiting.set(key, moved);
            setUnsaved(key, true);
          }
        }
      }
      memory.set(whole, JSON.stringify(merged));
      if (localRows?.size === 0) forget(whole);
      if (keptRows) {
        if (pending.size > 0) legacyEngineKeys.add(whole);
        else waiting.set(whole, "");
      }
    }
    return true;
  };

  isRead = await hydrate();
  if (isRead) {
    for (const { whole } of KINDS) await send(whole);
  } else {
    for (const { whole } of KINDS) memory.set(whole, local.getItem(whole) ?? "[]");
  }

  const apply = (key: string, value: string) => {
    const kind = kindOfKey(key);
    if (!kind) {
      local.setItem(key, value);
      return;
    }
    const rows = chatsOf(memory.get(kind.whole) ?? "[]", mergedChatRows) ?? new Map<string, z.infer<typeof chatRows>>();
    for (const chat of rows.keys()) {
      if (chatKey(kind.prefix, chat) === key) {
        rows.delete(chat);
        known.get(kind.whole)?.delete(chat);
      }
    }
    if (value) {
      const chat = perChatSchema.parse(JSON.parse(value)).entries;
      const id = chat[0]?.[0];
      if (id !== undefined) {
        rows.set(id, chat);
        known.get(kind.whole)?.set(id, JSON.stringify(chat));
      }
    }
    memory.set(kind.whole, JSON.stringify([...rows.values()].flat()));
  };

  const save = async () => {
    if (!isRead) {
      if (!(await hydrate())) return;
      for (const key of waiting.keys()) {
        if (key.length > PER_CHAT_KEY_BYTES && !hashed.has(key)) await hashKey(key);
      }
      for (const [key, value] of waiting) {
        if (KINDS.some(({ whole }) => key === whole)) continue;
        const saved = entries[hashed.get(key) ?? key];
        if (saved !== undefined && saved !== value) {
          waiting.delete(key);
          conflict(key, value, saved);
        } else apply(key, value);
      }
      isRead = true;
      setUnsaved(PATH, false);
      generation++;
      notify();
    }
    await Promise.all([...new Set([...sending.keys(), ...waiting.keys()])].map(send));
    while (sending.size) await Promise.all(sending.values());
  };

  let flushing: Promise<void> | undefined;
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
    flush: () => (flushing ??= save().finally(() => { flushing = undefined; })),
    unload: () => {
      if (!isRead) return;
      for (const [key, value] of new Map([...inFlight, ...waiting])) {
        if (!conflicts.has(key)) void keepNow(key, value, true).catch(() => setUnsaved(key, true));
      }
    },
    generation: () => generation,
    conflict: () => conflicts.values().next().value,
    resolve: (choice, useMine) => {
      if (conflicts.get(choice.key) !== choice) return;
      const { key, mine, saved } = choice;
      conflicts.delete(key);
      apply(key, useMine ? mine : saved);
      if (useMine) queue(key, mine);
      else {
        acknowledge(key);
        const kind = kindOfKey(key);
        if (kind && migrating.get(kind.whole)?.size === 0 && legacyEngineKeys.delete(kind.whole)) queue(kind.whole, "");
        setUnsaved(key, false);
      }
      generation++;
      notify();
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
