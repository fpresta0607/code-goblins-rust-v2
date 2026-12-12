import test from "node:test";
import assert from "node:assert/strict";
import { MAX_KEPT_VALUE_BYTES } from "../kept-limits.ts";
import { createAttachmentStore } from "../chat-attachments.ts";
import { createDraftStore, DRAFT_STORAGE_KEY, EDIT_STORAGE_KEY, STORED_DRAFT_COUNT } from "../chat-drafts.ts";
import { engineKeeper, openKeptPreferences, type KeptEngine } from "./kept-preferences.ts";
import type { PreferenceStorage } from "./preferences.ts";

function deferred() {
  let resolve!: () => void;
  const promise = new Promise<void>((finish) => { resolve = finish; });
  return { promise, resolve };
}

function memory(entries: Record<string, string> = {}): PreferenceStorage & { stored: Map<string, string>; forget: (key: string) => void } {
  const stored = new Map<string, string>(Object.entries(entries));
  return { stored, getItem: (key) => stored.get(key) ?? null, setItem: (key, value) => void stored.set(key, value), forget: (key) => void stored.delete(key) };
}

function engine(entries: Record<string, string> = {}, isRefusing = () => false, shared = new Map(Object.entries(entries))) {
  const kept = shared;
  const sent: [string, string][] = [];
  const answers: (() => void)[] = [];
  const keeper: KeptEngine = {
    read: async () => Object.fromEntries(kept),
    keep: (key, value) => {
      sent.push([key, value]);
      return new Promise((resolve, reject) => {
        answers.push(() => {
          if (isRefusing()) return reject(new Error("engine stopping"));
          if (value === "") kept.delete(key);
          else kept.set(key, value);
          resolve();
        });
      });
    },
  };
  const answer = async () => {
    answers.shift()?.();
    await settled();
  };
  return { keeper, kept, sent, answer };
}

const settled = () => new Promise((resolve) => setImmediate(resolve));
const stored = (at: number, ...entries: unknown[]) => JSON.stringify({ at, entries });

async function opened(entries: Record<string, string> = {}, local = memory(), isRefusing = () => false) {
  const fake = engine(entries, isRefusing);
  const preferences = await openKeptPreferences(fake.keeper, local, local.forget);
  return { ...fake, local, preferences };
}

async function opening(local: ReturnType<typeof memory>, fake: ReturnType<typeof engine>, answers: number) {
  const pending = openKeptPreferences(fake.keeper, local, local.forget);
  await settled();
  for (let answered = 0; answered < answers; answered += 1) await fake.answer();
  return pending;
}

test("a new origin starts from the layout the engine kept", async () => {
  const { local, preferences } = await opened({ "goblins-tiles": '{"tiles":["ceo"]}' });

  assert.equal(preferences.storage.getItem("goblins-tiles"), '{"tiles":["ceo"]}');
  assert.equal(local.getItem("goblins-tiles"), '{"tiles":["ceo"]}');
});

test("restored drafts are put back in the order they were written and never reach browser storage", async () => {
  const { local, preferences } = await opened({
    "draft.pip": stored(2, ["pip", "second"]),
    "draft.ceo": stored(1, ["ceo", "first"]),
  });

  assert.equal(preferences.storage.getItem(DRAFT_STORAGE_KEY), '[["ceo","first"],["pip","second"]]');
  assert.equal(local.getItem(DRAFT_STORAGE_KEY), null);
  assert.equal(local.getItem("draft.ceo"), null);
});

test("an edit to one chat sends that chat's entry only, and clearing it forgets the entry", async () => {
  const { preferences, sent, answer } = await opened({ "draft.pip": stored(1, ["pip", "kept"]) });
  const storage = preferences.storage;

  storage.setItem(DRAFT_STORAGE_KEY, '[["pip","kept"],["ceo","hello"]]');
  await answer();
  createDraftStore(storage).write("ceo", "");
  await answer();

  assert.deepEqual(
    sent.map(([key]) => key),
    ["draft.ceo", "draft.ceo"],
  );
  assert.equal(sent[1]?.[1], "");
});

test("two windows editing different chats never erase each other's drafts", async () => {
  const shared = new Map<string, string>();
  const one = engine({}, () => false, shared);
  const two = engine({}, () => false, shared);
  const first = await openKeptPreferences(one.keeper, memory(), () => {});
  const second = await openKeptPreferences(two.keeper, memory(), () => {});

  first.storage.setItem(DRAFT_STORAGE_KEY, '[["ceo","from the first window"]]');
  second.storage.setItem(DRAFT_STORAGE_KEY, '[["pip","from the second window"]]');
  await one.answer();
  await two.answer();
  second.storage.setItem(DRAFT_STORAGE_KEY, '[["pip","edited again"]]');
  await two.answer();

  assert.deepEqual(
    [...shared.keys()].sort(),
    ["draft.ceo", "draft.pip"],
  );
  assert.deepEqual(JSON.parse(shared.get("draft.ceo") ?? "{}").entries, [["ceo", "from the first window"]]);
  assert.deepEqual(JSON.parse(shared.get("draft.pip") ?? "{}").entries, [["pip", "edited again"]]);
});

test("a legacy browser copy of the drafts moves to the engine chat by chat and is then removed", async () => {
  const local = memory({ [DRAFT_STORAGE_KEY]: '[["ceo","old"],["pip","older"]]' });
  const fake = engine();
  const pending = openKeptPreferences(fake.keeper, local, local.forget);
  await settled();
  assert.equal(local.getItem(DRAFT_STORAGE_KEY), '[["ceo","old"],["pip","older"]]', "the copy stays until the engine has it");
  await fake.answer();
  await fake.answer();
  const preferences = await pending;

  assert.deepEqual([...fake.kept.keys()].sort(), ["draft.ceo", "draft.pip"]);
  assert.equal(local.getItem(DRAFT_STORAGE_KEY), null);
  assert.equal(preferences.storage.getItem(DRAFT_STORAGE_KEY), '[["ceo","old"],["pip","older"]]');
});

test("a legacy copy the engine refused stays, shows as unsaved, and goes after a later write is acknowledged", async () => {
  let isRefusing = true;
  const local = memory({ [DRAFT_STORAGE_KEY]: '[["ceo","old"]]' });
  const fake = engine({}, () => isRefusing);
  const preferences = await opening(local, fake, 1);

  assert.equal(local.getItem(DRAFT_STORAGE_KEY), '[["ceo","old"]]');
  assert.equal(preferences.isUnsaved(), true);
  isRefusing = false;
  preferences.storage.setItem(DRAFT_STORAGE_KEY, '[["ceo","old"],["pip","new"]]');
  await fake.answer();
  await fake.answer();

  assert.equal(local.getItem(DRAFT_STORAGE_KEY), null, "no plaintext copy outlives an acknowledged write");
  assert.deepEqual([...fake.kept.keys()].sort(), ["draft.ceo", "draft.pip"]);
  assert.equal(preferences.isUnsaved(), false);
});

test("a whole-entry draft key an earlier build left in the engine is split and then forgotten", async () => {
  const fake = engine({ [DRAFT_STORAGE_KEY]: '[["ceo","kept"]]' });
  const local = memory();
  const preferences = await opening(local, fake, 2);

  assert.deepEqual([...fake.kept.keys()], ["draft.ceo"]);
  assert.equal(preferences.storage.getItem(DRAFT_STORAGE_KEY), '[["ceo","kept"]]');
});

test("a value over the engine's byte limit is never sent, from an edit or from the legacy move", async () => {
  const huge = "\u6f22".repeat(MAX_KEPT_VALUE_BYTES / 3 + 1);
  const local = memory({ [DRAFT_STORAGE_KEY]: JSON.stringify([["old", huge]]) });
  const fake = engine();
  const preferences = await opening(local, fake, 0);
  preferences.storage.setItem("goblins-tiles", huge);

  assert.deepEqual(fake.sent, []);
  assert.equal(preferences.isUnsaved(), true);
  assert.notEqual(local.getItem(DRAFT_STORAGE_KEY), null, "what could not be moved stays where it was");
});

test("coalescing: only the newest value of an entry is sent once the last send lands", async () => {
  const { preferences, sent, kept, answer } = await opened();
  const storage = preferences.storage;

  storage.setItem("goblins-tiles", "[h]");
  storage.setItem("goblins-tiles", "[hi]");
  storage.setItem("goblins-tiles", "[hi!]");
  assert.equal(storage.getItem("goblins-tiles"), "[hi!]");
  assert.deepEqual(sent, [["goblins-tiles", "[h]"]]);
  await answer();
  await answer();

  assert.deepEqual(sent, [["goblins-tiles", "[h]"], ["goblins-tiles", "[hi!]"]]);
  assert.equal(kept.get("goblins-tiles"), "[hi!]");
});

test("a write the engine refused shows as unsaved until the next write of that entry lands", async () => {
  let isRefusing = true;
  const { preferences, kept, answer } = await opened({}, memory(), () => isRefusing);
  const heard: boolean[] = [];
  preferences.subscribe(() => heard.push(preferences.isUnsaved()));

  preferences.storage.setItem("goblins-tiles", "{1}");
  await answer();
  assert.equal(preferences.isUnsaved(), true);
  isRefusing = false;
  preferences.storage.setItem("goblins-tiles", "{2}");
  await answer();

  assert.deepEqual(Object.fromEntries(kept), { "goblins-tiles": "{2}" });
  assert.equal(preferences.isUnsaved(), false);
  assert.deepEqual(heard, [true, false]);
});

test("a failed first read keeps the browser copy and reports unsaved", async () => {
  const local = memory({ [DRAFT_STORAGE_KEY]: '[["ceo","mine"]]' });
  const fake = engine();
  fake.keeper.read = async () => { throw new Error("offline"); };

  const preferences = await openKeptPreferences(fake.keeper, local, local.forget);

  assert.equal(preferences.isUnsaved(), true);
  assert.equal(local.getItem(DRAFT_STORAGE_KEY), '[["ceo","mine"]]');
  assert.deepEqual(fake.sent, []);
});

test("an acknowledgement only removes that chat from a partially migrated browser copy", async () => {
  const local = memory({ [DRAFT_STORAGE_KEY]: '[["ceo","old"],["pip","older"]]' });
  let isRefusing = true;
  const fake = engine({}, () => isRefusing);
  const preferences = await opening(local, fake, 2);
  isRefusing = false;

  createDraftStore(preferences.storage).write("pip", "new");
  await fake.answer();

  assert.equal(local.getItem(DRAFT_STORAGE_KEY), '[["ceo","old"]]');
  assert.equal(preferences.isUnsaved(), true);
  await fake.answer();
  assert.equal(local.getItem(DRAFT_STORAGE_KEY), null);
});

test("leaving the page serializes the last edit and reports a refused final save", async () => {
  let isRefusing = false;
  const { preferences, sent, answer } = await opened({}, memory(), () => isRefusing);
  preferences.storage.setItem("goblins-tiles", "{1}");
  preferences.storage.setItem("goblins-tiles", "{2}");

  preferences.flush();
  assert.deepEqual(sent, [["goblins-tiles", "{1}"]]);
  await answer();
  isRefusing = true;
  await answer();

  assert.deepEqual(sent, [["goblins-tiles", "{1}"], ["goblins-tiles", "{2}"]]);
  assert.equal(preferences.isUnsaved(), true);
});

test("a failed write still releases the newer final edit", async () => {
  let isRefusing = true;
  const { preferences, kept, answer } = await opened({}, memory(), () => isRefusing);
  const drafts = createDraftStore(preferences.storage);
  drafts.write("pip", "first");
  drafts.write("pip", "second");

  const flushed = preferences.flush();
  await answer();
  isRefusing = false;
  await answer();
  await flushed;

  assert.deepEqual(JSON.parse(kept.get("draft.pip") ?? "{}").entries, [["pip", "second"]]);
  assert.equal(preferences.isUnsaved(), false);
});

test("clearing a draft after a refused migration cannot restore the old engine copy", async () => {
  let isRefusing = true;
  const fake = engine({ [DRAFT_STORAGE_KEY]: '[["pip","old"]]' }, () => isRefusing);
  const preferences = await opening(memory(), fake, 1);
  isRefusing = false;

  createDraftStore(preferences.storage).write("pip", "");
  await fake.answer();
  await fake.answer();

  assert.equal(fake.kept.size, 0);
  assert.equal(preferences.isUnsaved(), false);
});

test("three hundred chats in turn stay within the engine limit and restore the latest thirty", { timeout: 5000 }, async () => {
  const kept = new Map<string, string>();
  let refused = false;
  const keeper: KeptEngine = {
    read: async () => Object.fromEntries(kept),
    keep: async (key, value) => {
      if (!value) kept.delete(key);
      else if (!kept.has(key) && kept.size >= 256) {
        refused = true;
        throw new Error("full");
      } else kept.set(key, value);
    },
  };
  const preferences = await openKeptPreferences(keeper, memory(), () => {});
  const drafts = createDraftStore(preferences.storage);

  for (let index = 0; index < 300; index++) {
    drafts.write("chat-" + index, "new");
    await preferences.flush();
  }
  const restored = await openKeptPreferences(keeper, memory(), () => {});

  assert.equal(refused, false);
  assert.equal(kept.size, STORED_DRAFT_COUNT);
  assert.equal(createDraftStore(restored.storage).read("chat-269"), "");
  assert.equal(createDraftStore(restored.storage).read("chat-299"), "new");
});

test("maximum length chat ids have distinct bounded keys that survive restart and clear", { timeout: 5000 }, async () => {
  const ids = ["_.".repeat(47) + "ab", "_.".repeat(47) + "ac"];
  const local = memory({ [DRAFT_STORAGE_KEY]: JSON.stringify(ids.map((id) => [id, id])) });
  const kept = new Map<string, string>();
  const keeper: KeptEngine = {
    read: async () => Object.fromEntries(kept),
    keep: async (key, value) => { if (value) kept.set(key, value); else kept.delete(key); },
  };

  const first = await openKeptPreferences(keeper, local, local.forget);
  const restored = await openKeptPreferences(keeper, memory(), () => {});

  assert.equal(first.isUnsaved(), false);
  assert.equal(kept.size, 2);
  for (const key of kept.keys()) assert.match(key, /^draft\.[a-zA-Z0-9_.-]{1,58}$/);
  const drafts = createDraftStore(restored.storage);
  for (const id of ids) assert.equal(drafts.read(id), id);
  drafts.write(ids[0], "");
  await restored.flush();
  assert.equal(kept.size, 1);
});

test("entries do not wait for each other", async () => {
  const { preferences, sent } = await opened();

  preferences.storage.setItem("goblins-tiles", "{}");
  preferences.storage.setItem("goblins-tour", "done");

  assert.deepEqual(sent, [["goblins-tiles", "{}"], ["goblins-tour", "done"]]);
});

test("the engine keeper sends the owner token and refuses an answer that is not the contract", async () => {
  const asked: { path: string; init: RequestInit }[] = [];
  const answers = [new Response(JSON.stringify({ entries: { "goblins-tiles": "{}" }, revisions: { "goblins-tiles": "other:1" } })), new Response(null, { status: 204 }), new Response(JSON.stringify({ entries: [1] })), new Response("{}", { status: 503 })];
  const fetcher = (async (path: string, init: RequestInit) => {
    asked.push({ path, init });
    return answers.shift()!;
  }) as typeof fetch;
  const keeper = engineKeeper("owner-token", fetcher);

  assert.deepEqual(await keeper.read(), { "goblins-tiles": "{}" });
  await keeper.keep("goblins-drafts", "[]");
  await assert.rejects(keeper.read());
  await assert.rejects(keeper.keep("goblins-drafts", "[]"), /503/);

  assert.deepEqual(
    asked.map(({ path, init }) => [path, init.method ?? "GET", (init.headers as Record<string, string>)["X-Goblins-Token"]]),
    [
      ["/v2/ui-state", "GET", "owner-token"],
      ["/v2/ui-state", "PUT", "owner-token"],
      ["/v2/ui-state", "GET", "owner-token"],
      ["/v2/ui-state", "PUT", "owner-token"],
    ],
  );
  const change = JSON.parse(String(asked[1].init.body));
  assert.ok(change.writer);
  assert.deepEqual(change, { key: "goblins-drafts", value: "[]", base: "", sequence: 1, writer: change.writer });
});

test("a transient read failure restores the saved layout before an edit", { timeout: 5000 }, async () => {
  const fake = engine({ "goblins-tiles": "saved" });
  const read = fake.keeper.read;
  let calls = 0;
  fake.keeper.read = async () => {
    calls += 1;
    if (calls === 1) throw new Error("offline");
    return read();
  };
  const local = memory();
  const preferences = await openKeptPreferences(fake.keeper, local, local.forget);
  const initial = preferences.storage.getItem("goblins-tiles");
  preferences.storage.setItem("goblins-tiles", "edited");
  await fake.answer();

  assert.equal(initial, "saved");
  assert.deepEqual(fake.sent, [["goblins-tiles", "edited"]]);
  assert.equal(preferences.isUnsaved(), false);
});

test("a failed hydration suppresses mount writes", async () => {
  const fake = engine();
  fake.keeper.read = async () => { throw new Error("offline"); };
  const local = memory();
  const preferences = await openKeptPreferences(fake.keeper, local, local.forget);

  preferences.storage.setItem("goblins-tiles", "default");
  await settled();

  assert.deepEqual(fake.sent, []);
  assert.equal(preferences.isUnsaved(), true);
});

test("a differing legacy draft stays available for an explicit choice", async () => {
  const legacy = '[["ceo","local words"]]';
  const local = memory({ [DRAFT_STORAGE_KEY]: legacy });
  const { preferences, sent } = await opened({ "draft.ceo": stored(1, ["ceo","engine words"]) }, local);

  assert.equal(local.getItem(DRAFT_STORAGE_KEY), legacy);
  assert.equal(preferences.isUnsaved(), true);
  assert.deepEqual(sent, []);
  const choice = preferences.conflict();
  assert.ok(choice);
  preferences.resolve(choice, false);
  assert.equal(local.getItem(DRAFT_STORAGE_KEY), null);
  assert.equal(createDraftStore(preferences.storage).read("ceo"), "engine words");
});

test("unloading sends every latest entry before earlier writes answer", async () => {
  const { preferences, sent } = await opened();
  const drafts = createDraftStore(preferences.storage);
  drafts.write("pip", "first");
  drafts.write("pip", "last");
  drafts.write("ceo", "mine");

  preferences.unload();

  assert.deepEqual(sent.slice(-2).map(([key, value]) => [key, JSON.parse(value).entries[0][1]]).sort(), [["draft.ceo", "mine"], ["draft.pip", "last"]]);
});

test("the shell cannot leave until the last acknowledged edit", { timeout: 5000 }, async () => {
  const { preferences, answer, kept } = await opened();
  const drafts = createDraftStore(preferences.storage);
  drafts.write("ceo", "held");
  drafts.write("ceo", "final");
  let hasLeft = false;

  const leaving = preferences.flush().then(() => { hasLeft = true; });
  await answer();
  assert.equal(hasLeft, false);
  await answer();
  await leaving;

  assert.equal(hasLeft, true);
  assert.deepEqual(JSON.parse(kept.get("draft.ceo") ?? "{}").entries, [["ceo", "final"]]);
});

test("keeping the local draft waits for an acknowledgement before removing it", { timeout: 5000 }, async () => {
  const local = memory({ [DRAFT_STORAGE_KEY]: '[["ceo","local"]]' });
  const { preferences, answer, kept } = await opened({ "draft.ceo": stored(5, ["ceo","other"]) }, local);
  const choice = preferences.conflict();
  assert.ok(choice);

  preferences.resolve(choice, true);
  assert.ok(local.getItem(DRAFT_STORAGE_KEY));
  await answer();

  assert.equal(local.getItem(DRAFT_STORAGE_KEY), null);
  assert.deepEqual(JSON.parse(kept.get("draft.ceo") ?? "{}").entries, [["ceo","local"]]);
  assert.equal(preferences.isUnsaved(), false);
});

test("recovering hydration keeps an offline edit beside a different saved draft", { timeout: 5000 }, async () => {
  const fake = engine({ "draft.ceo": stored(5, ["ceo", "saved"]) });
  const read = fake.keeper.read;
  fake.keeper.read = async () => { throw new Error("offline"); };
  const local = memory();
  const preferences = await openKeptPreferences(fake.keeper, local, local.forget);
  createDraftStore(preferences.storage).write("ceo", "offline");

  fake.keeper.read = read;
  await preferences.flush();

  assert.deepEqual(fake.sent, []);
  assert.match(preferences.conflict()?.mine ?? "", /offline/);
  assert.match(preferences.conflict()?.saved ?? "", /saved/);
});

test("a late upload and edit from old stores preserve chats recovered during hydration", { timeout: 5000 }, async () => {
  const file = { id: "saved", name: "saved.txt", bytes: 4, kind: "text" } as const;
  const kept = new Map([
    ["files.other", stored(1, ["other", [file]])],
    ["edits.other", stored(2, ["other", "queued", "saved", 3])],
  ]);
  let offline = true;
  const keeper: KeptEngine = {
    read: async () => {
      if (offline) throw new Error("offline");
      return Object.fromEntries(kept);
    },
    keep: async (key, value) => { if (value) kept.set(key, value); else kept.delete(key); },
  };
  const preferences = await openKeptPreferences(keeper, memory(), () => {});
  const uploads = createAttachmentStore(preferences.storage);
  const edits = createDraftStore(preferences.storage);
  uploads.begin("mine", { key: "pending", name: "mine.txt", bytes: 7 });
  offline = false;
  await preferences.flush();

  uploads.settle("mine", "pending", { ...file, name: "mine.txt", id: "mine", bytes: 7 });
  edits.writeEdit("mine", "own", { text: "late", revision: 1 });
  await preferences.flush();
  const restored = await openKeptPreferences(keeper, memory(), () => {});

  assert.deepEqual([...kept.keys()].sort(), ["edits.mine", "edits.other", "files.mine", "files.other"]);
  for (const storage of [preferences.storage, restored.storage]) {
    assert.equal(createAttachmentStore(storage).read("other")[0]?.id, "saved");
    assert.equal(createDraftStore(storage).readEdits("other").get("queued")?.text, "saved");
    assert.equal(createAttachmentStore(storage).read("mine")[0]?.id, "mine");
    assert.equal(createDraftStore(storage).readEdits("mine").get("own")?.text, "late");
  }
});

test("an offline edit to a hashed chat waits for the owner after hydration", { timeout: 5000 }, async () => {
  const chat = "long".repeat(20);
  const kept = new Map<string, string>();
  let offline = false;
  const keeper: KeptEngine = {
    read: async () => {
      if (offline) throw new Error("offline");
      return Object.fromEntries(kept);
    },
    keep: async (key, value) => { kept.set(key, value); },
  };
  const first = await openKeptPreferences(keeper, memory(), () => {});
  createDraftStore(first.storage).write(chat, "saved");
  await first.flush();
  offline = true;
  const next = await openKeptPreferences(keeper, memory(), () => {});
  createDraftStore(next.storage).write(chat, "mine");

  offline = false;
  await next.flush();

  assert.match(next.conflict()?.mine ?? "", /mine/);
  assert.match(next.conflict()?.saved ?? "", /saved/);
  assert.match([...kept.values()][0], /saved/);
});

test("typing during a stalled legacy migration cannot replace a saved draft", { timeout: 5000 }, async () => {
  const local = memory({ [DRAFT_STORAGE_KEY]: '[["old","legacy"]]' });
  const started = deferred();
  const release = deferred();
  const sent: string[] = [];
  let offline = true;
  const preferences = await openKeptPreferences({
    read: async () => {
      if (offline) throw new Error("offline");
      return { "draft.ceo": stored(1, ["ceo", "saved"]), "draft.other": stored(2, ["other", "unchanged"]) };
    },
    keep: async (key) => {
      sent.push(key);
      started.resolve();
      await release.promise;
    },
  }, local, local.forget);
  offline = false;
  const saving = preferences.flush();
  await started.promise;

  createDraftStore(preferences.storage).write("ceo", "typed");
  release.resolve();
  await saving;

  assert.deepEqual(sent, ["draft.old"]);
  assert.match(preferences.conflict()?.mine ?? "", /typed/);
  assert.match(preferences.conflict()?.saved ?? "", /saved/);
});

test("only final writes within the outstanding UTF-8 keepalive budget use it", { timeout: 5000 }, async () => {
  const flags: boolean[] = [];
  const gate = deferred();
  const keeper = engineKeeper("owner", async (_, init) => {
    flags.push(Boolean(init?.keepalive));
    await gate.promise;
    return new Response(null, { status: 204 });
  });
  const large = "文".repeat(22000);
  const half = "文".repeat(11000);

  const writes = [keeper.keep("large", large, true), keeper.keep("one", half, true), keeper.keep("two", half, true)];
  gate.resolve();
  await Promise.all(writes);
  await keeper.keep("three", half, true);
  await keeper.keep("large", large);

  assert.deepEqual(flags, [false, true, false, true, false]);
});

for (const [key, maximum] of [["entries", 256], ["revisions", 10_000]] as const) {
  test(`Home accepts ${maximum} ${key} and refuses one more before reading values`, async () => {
    const rows = Object.fromEntries(Array.from({ length: maximum }, (_, index) => ["draft." + index, "saved"]));
    const keeper = engineKeeper("owner", async () => {
      const response = new Response();
      response.json = async () => ({ entries: {}, revisions: {}, [key]: rows });
      return response;
    });

    await keeper.read();
    Object.defineProperty(rows, "extra", { enumerable: true, get: () => assert.fail("read an oversized record") });
    await assert.rejects(keeper.read(), { name: "ZodError" });
  });
}

test("Home restores a full set of queued edits but skips an oversized set or row", async () => {
  const edits = Array.from({ length: STORED_DRAFT_COUNT }, (_, index) => ["pip", String(index), "edit", 1]);
  const { preferences } = await opened({
    "edits.pip": stored(1, ...edits),
    "edits.other": stored(2, ...Array(STORED_DRAFT_COUNT + 1).fill(["other", "queued", "edit", 1])),
    "edits.wide": stored(3, ["wide", "queued", "edit", 1, "extra"]),
  });

  assert.deepEqual(JSON.parse(preferences.storage.getItem(EDIT_STORAGE_KEY) ?? "[]"), edits);
});

test("an oversized legacy draft list is never erased as though it had migrated", async () => {
  const legacy = JSON.stringify(Array.from({ length: STORED_DRAFT_COUNT + 1 }, (_, index) => [String(index), "draft"]));
  const writes: string[] = [];
  const preferences = await openKeptPreferences({
    read: async () => ({ [DRAFT_STORAGE_KEY]: legacy }),
    keep: async (key) => { writes.push(key); },
  }, memory(), () => {});

  assert.deepEqual(writes, []);
  assert.equal(preferences.isUnsaved(), true);
});

test("resolving a draft preserves chats restored from more than one full draft list", async () => {
  const drafts = Array.from({ length: STORED_DRAFT_COUNT + 1 }, (_, index) => ["chat-" + index, "saved"]);
  const entries = Object.fromEntries(drafts.map(([chat, text], index) => ["draft." + chat, stored(index, [chat, text])]));
  const local = memory({ [DRAFT_STORAGE_KEY]: '[["chat-0","mine"]]' });
  const { preferences } = await opened(entries, local);
  const choice = preferences.conflict();
  assert.ok(choice);

  preferences.resolve(choice, false);

  const restored = createDraftStore(preferences.storage);
  for (const [chat, text] of drafts) assert.equal(restored.read(chat), text);
});
