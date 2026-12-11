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
  const keeper: KeptEngine = {
    read: async () => Object.fromEntries(kept),
    keep: async (key, value) => {
      sent.push([key, value]);
      if (isRefusing()) throw new Error("engine stopping");
      kept.set(key, value);
    },
  };
  return { keeper, kept, sent };
}

function manualTimers() {
  let pending: (() => void) | null = null;
  return {
    timers: {
      set: (run: () => void) => {
        pending = run;
        return run;
      },
      clear: () => {
        pending = null;
      },
    },
    elapse: () => {
      const run = pending;
      pending = null;
      run?.();
    },
  };
}

const settled = () => new Promise((resolve) => setImmediate(resolve));

test("a new origin starts from the drafts and layout the engine kept", async () => {
  const local = memory();
  const { keeper } = engine({ "goblins-drafts": '[["ceo","half a thought"]]', "goblins-tiles": '{"tiles":["ceo"]}' });

  await restoreKept(keeper, local);

  assert.equal(local.getItem("goblins-drafts"), '[["ceo","half a thought"]]');
  assert.equal(local.getItem("goblins-tiles"), '{"tiles":["ceo"]}');
});

test("typing writes locally at once and keeps only the newest value after a pause", async () => {
  const local = memory();
  const { keeper, sent } = engine();
  const { timers, elapse } = manualTimers();
  const storage = keptStorage(local, keeper, timers);

  storage.setItem("goblins-drafts", "[h]");
  storage.setItem("goblins-drafts", "[hi]");
  assert.equal(storage.getItem("goblins-drafts"), "[hi]");
  assert.deepEqual(sent, []);
  elapse();
  await settled();

  assert.deepEqual(sent, [["goblins-drafts", "[hi]"]]);
});

test("a write the engine refused is sent again with the next one", async () => {
  let isRefusing = true;
  const { keeper, kept } = engine({}, () => isRefusing);
  const { timers, elapse } = manualTimers();
  const storage = keptStorage(memory(), keeper, timers);

  storage.setItem("goblins-tiles", "{1}");
  elapse();
  await settled();
  isRefusing = false;
  storage.setItem("goblins-drafts", "[x]");
  elapse();
  await settled();

  assert.deepEqual(Object.fromEntries(kept), { "goblins-tiles": "{1}", "goblins-drafts": "[x]" });
});

test("leaving the page sends what is waiting without the pause", async () => {
  const { keeper, sent } = engine();
  const storage = keptStorage(memory(), keeper, manualTimers().timers);

  storage.setItem("goblins-tour", "done");
  storage.flush();
  await settled();

  assert.deepEqual(sent, [["goblins-tour", "done"]]);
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
