import test from "node:test";
import assert from "node:assert/strict";
import { engineKeeper, keptStorage, restoreKept, type KeptEngine } from "./kept-preferences.ts";
import type { PreferenceStorage } from "./preferences.ts";

function memory(): PreferenceStorage & { stored: Map<string, string> } {
  const stored = new Map<string, string>();
  return { stored, getItem: (key) => stored.get(key) ?? null, setItem: (key, value) => void stored.set(key, value) };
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

test("a new origin starts from the drafts and layout the engine kept", async () => {
  const local = memory();
  const { keeper } = engine({ "goblins-drafts": '[["ceo","half a thought"]]', "goblins-tiles": '{"tiles":["ceo"]}' });

  await restoreKept(keeper, local);

  assert.equal(local.getItem("goblins-drafts"), '[["ceo","half a thought"]]');
  assert.equal(local.getItem("goblins-tiles"), '{"tiles":["ceo"]}');
});

test("typing writes locally at once and sends only the newest value once the last send lands", async () => {
  const local = memory();
  const { keeper, sent, kept, answer } = engine();
  const storage = keptStorage(local, keeper);

  storage.setItem("goblins-drafts", "[h]");
  storage.setItem("goblins-drafts", "[hi]");
  storage.setItem("goblins-drafts", "[hi!]");
  assert.equal(storage.getItem("goblins-drafts"), "[hi!]");
  assert.deepEqual(sent, [["goblins-drafts", "[h]"]]);
  await answer();
  await answer();

  assert.deepEqual(sent, [["goblins-drafts", "[h]"], ["goblins-drafts", "[hi!]"]]);
  assert.equal(kept.get("goblins-drafts"), "[hi!]");
});

test("a write the engine refused is sent again with the next write of that entry", async () => {
  let isRefusing = true;
  const { keeper, kept, sent, answer } = engine({}, () => isRefusing);
  const storage = keptStorage(memory(), keeper);

  storage.setItem("goblins-tiles", "{1}");
  await answer();
  assert.deepEqual(sent, [["goblins-tiles", "{1}"]]);
  isRefusing = false;
  storage.setItem("goblins-tiles", "{2}");
  await answer();

  assert.deepEqual(Object.fromEntries(kept), { "goblins-tiles": "{2}" });
});

test("entries do not wait for each other", async () => {
  const { keeper, sent } = engine();
  const storage = keptStorage(memory(), keeper);

  storage.setItem("goblins-tiles", "{}");
  storage.setItem("goblins-drafts", "[]");

  assert.deepEqual(sent, [["goblins-tiles", "{}"], ["goblins-drafts", "[]"]]);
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
