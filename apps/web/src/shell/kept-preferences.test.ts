import test from "node:test";
import assert from "node:assert/strict";
import { DRAFT_STORAGE_KEY } from "../chat-drafts.ts";
import { engineKeeper, openKeptPreferences, type KeptEngine } from "./kept-preferences.ts";
import type { PreferenceStorage } from "./preferences.ts";

function memory(entries: Record<string, string> = {}): PreferenceStorage & { stored: Map<string, string>; forget: (key: string) => void } {
  const stored = new Map<string, string>(Object.entries(entries));
  return { stored, getItem: (key) => stored.get(key) ?? null, setItem: (key, value) => void stored.set(key, value), forget: (key) => void stored.delete(key) };
}

function engine(entries: Record<string, string> = {}, isRefusing = () => false) {
  const kept = new Map(Object.entries(entries));
  const sent: [string, string][] = [];
  const answers: (() => void)[] = [];
  const keeper: KeptEngine = {
    read: async () => Object.fromEntries(kept),
    keep: (key, value) => {
      sent.push([key, value]);
      return new Promise((resolve, reject) => {
        answers.push(() => {
          if (isRefusing()) return reject(new Error("engine stopping"));
          kept.set(key, value);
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

async function opened(entries: Record<string, string> = {}, local = memory(), isRefusing = () => false) {
  const fake = engine(entries, isRefusing);
  const preferences = await openKeptPreferences(fake.keeper, local, local.forget);
  return { ...fake, local, preferences };
}

test("a new origin starts from the layout the engine kept", async () => {
  const { local, preferences } = await opened({ "goblins-tiles": '{"tiles":["ceo"]}' });

  assert.equal(preferences.storage.getItem("goblins-tiles"), '{"tiles":["ceo"]}');
  assert.equal(local.getItem("goblins-tiles"), '{"tiles":["ceo"]}');
});

test("restored drafts live in memory and never in this origin's browser storage", async () => {
  const { local, preferences, sent } = await opened({ [DRAFT_STORAGE_KEY]: '[["ceo","half a thought"]]' });

  assert.equal(preferences.storage.getItem(DRAFT_STORAGE_KEY), '[["ceo","half a thought"]]');
  preferences.storage.setItem(DRAFT_STORAGE_KEY, '[["ceo","more"]]');

  assert.equal(preferences.storage.getItem(DRAFT_STORAGE_KEY), '[["ceo","more"]]');
  assert.equal(local.getItem(DRAFT_STORAGE_KEY), null);
  assert.deepEqual(sent, [[DRAFT_STORAGE_KEY, '[["ceo","more"]]']]);
});

test("a legacy browser copy of the drafts moves to the engine and is then removed", async () => {
  const local = memory({ [DRAFT_STORAGE_KEY]: '[["ceo","old"]]' });
  const fake = engine();
  const opening = openKeptPreferences(fake.keeper, local, local.forget);
  await settled();
  assert.equal(local.getItem(DRAFT_STORAGE_KEY), '[["ceo","old"]]', "the copy stays until the engine has it");
  await fake.answer();
  const preferences = await opening;

  assert.deepEqual(Object.fromEntries(fake.kept), { [DRAFT_STORAGE_KEY]: '[["ceo","old"]]' });
  assert.equal(local.getItem(DRAFT_STORAGE_KEY), null);
  assert.equal(preferences.storage.getItem(DRAFT_STORAGE_KEY), '[["ceo","old"]]');
});

test("a legacy copy stays when the engine refuses it, and is shown as unsaved", async () => {
  const local = memory({ [DRAFT_STORAGE_KEY]: '[["ceo","old"]]' });
  const fake = engine({}, () => true);
  const opening = openKeptPreferences(fake.keeper, local, local.forget);
  await settled();
  await fake.answer();
  const preferences = await opening;

  assert.equal(local.getItem(DRAFT_STORAGE_KEY), '[["ceo","old"]]');
  assert.equal(preferences.storage.getItem(DRAFT_STORAGE_KEY), '[["ceo","old"]]');
  assert.equal(preferences.isUnsaved(), true);
});

test("when the engine already holds the drafts, its copy wins and the browser copy is removed", async () => {
  const local = memory({ [DRAFT_STORAGE_KEY]: '[["ceo","stale"]]' });

  const { preferences } = await opened({ [DRAFT_STORAGE_KEY]: '[["ceo","kept"]]' }, local);

  assert.equal(preferences.storage.getItem(DRAFT_STORAGE_KEY), '[["ceo","kept"]]');
  assert.equal(local.getItem(DRAFT_STORAGE_KEY), null);
});

test("typing writes at once and sends only the newest value once the last send lands", async () => {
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
  const { preferences, kept, sent, answer } = await opened({}, memory(), () => isRefusing);
  const heard: boolean[] = [];
  preferences.subscribe(() => heard.push(preferences.isUnsaved()));

  preferences.storage.setItem(DRAFT_STORAGE_KEY, "[1]");
  await answer();
  assert.equal(preferences.isUnsaved(), true);
  isRefusing = false;
  preferences.storage.setItem(DRAFT_STORAGE_KEY, "[2]");
  await answer();

  assert.deepEqual(sent, [[DRAFT_STORAGE_KEY, "[1]"], [DRAFT_STORAGE_KEY, "[2]"]]);
  assert.deepEqual(Object.fromEntries(kept), { [DRAFT_STORAGE_KEY]: "[2]" });
  assert.equal(preferences.isUnsaved(), false);
  assert.deepEqual(heard, [true, false]);
});

test("entries do not wait for each other", async () => {
  const { preferences, sent } = await opened();

  preferences.storage.setItem("goblins-tiles", "{}");
  preferences.storage.setItem("goblins-tour", "done");

  assert.deepEqual(sent, [["goblins-tiles", "{}"], ["goblins-tour", "done"]]);
});

test("the engine keeper sends the owner token and refuses an answer that is not the contract", async () => {
  const asked: { path: string; init: RequestInit }[] = [];
  const answers = [new Response(JSON.stringify({ entries: { "goblins-tiles": "{}" } })), new Response(null, { status: 204 }), new Response(JSON.stringify({ entries: [1] })), new Response("{}", { status: 503 })];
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
  assert.equal(asked[1].init.body, JSON.stringify({ key: "goblins-drafts", value: "[]" }));
});
