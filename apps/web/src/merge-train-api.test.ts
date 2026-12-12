import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { ApiError } from "./client.ts";
import PINNED from "./gallery/merge-train.json" with { type: "json" };
import { createMergeTrainClient, ENTRY_STATES, readRemoval, readTrain } from "./merge-train-api.ts";

const OWNER = ["owner", "pass"].join("-");
const LINE_BREAK = String.fromCharCode(10);
const NUL = String.fromCharCode(0);
const ESCAPE = String.fromCharCode(0x1b);
const NEXT_LINE = String.fromCharCode(0x85);
const RIGHT_TO_LEFT_OVERRIDE = String.fromCharCode(0x202e);
const FIRST_STRONG_ISOLATE = String.fromCharCode(0x2068);
const LEFT_TO_RIGHT_MARK = String.fromCharCode(0x200e);
const ZERO_WIDTH_SPACE = String.fromCharCode(0x200b);
const HEAD = "4d".repeat(20);
const POSSIBLE_MERGE = "the owner removed it while a push or a merge of its pull request may have happened; inspect the pull request before landing the task again";

const MAX_DATE_MS = 8_640_000_000_000_000;
const ENTRY = PINNED.entries[0];
const withEntry = (change: Record<string, unknown>) => ({ ...PINNED, entries: [{ ...ENTRY, ...change }] });
const entries = (count: number) => Array.from({ length: count }, (_, index) => ({ ...ENTRY, id: `land-${index}`, position: index + 1 }));
const HOLD = PINNED.hold;
const withHold = (change: Record<string, unknown>) => ({ ...PINNED, hold: { ...HOLD, ...change } });
const NO_HOLD = Object.fromEntries(Object.entries(PINNED).filter(([key]) => key !== "hold"));
const ENGINE_LANDING = new URL("../../../crates/goblins-core/src/tasks/landing.rs", import.meta.url);
const ENGINE_ENTRY_STATES = /#\[serde\(rename_all = "snake_case"\)\]\s*pub enum EntryState \{([^}]*)\}/;
const snakeCase = (name: string) => name.replace(/[A-Z]/g, (letter, at: number) => `${at === 0 ? "" : "_"}${letter.toLowerCase()}`);

test("the reader knows exactly the entry states the engine writes", () => {
  const variants = readFileSync(ENGINE_LANDING, "utf8").match(ENGINE_ENTRY_STATES)?.[1];
  assert.ok(variants, "the engine declares its entry states as one enum serialized in snake case");
  const engine = variants
    .split(",")
    .map((name) => name.trim())
    .filter((name) => name !== "")
    .map(snakeCase);
  assert.deepEqual([...ENTRY_STATES].sort(), engine.sort());
});

test("the pinned reply of a project's train reads whole", () => {
  assert.deepEqual(readTrain(PINNED, "atlas"), PINNED);
});

test("a held train reads with the engine's reason and the moment it was held", () => {
  assert.deepEqual(readTrain(PINNED, "atlas").hold, { reason: "the default branch is broken until the release fix lands", held_at_ms: 1_765_280_000_000 });
});

const NOT_HELD: readonly (readonly [string, unknown])[] = [
  ["a train with no hold", NO_HOLD],
  ["a train whose hold is null", { ...PINNED, hold: null }],
];

for (const [name, value] of NOT_HELD) {
  test(`${name} reads as not held`, () => {
    assert.equal(readTrain(value, "atlas").hold, null);
  });
}

const ACCEPTED: readonly (readonly [string, unknown])[] = [
  ["an empty train", { project_id: "atlas", entries: [], open_not_listed: 0 }],
  ["an empty train the engine holds", { project_id: "atlas", hold: HOLD, entries: [], open_not_listed: 0 }],
  ["a hold reason of exactly 1024 bytes", withHold({ reason: "h".repeat(1024) })],
  ["a hold reason of 341 three-byte characters", withHold({ reason: "€".repeat(341) })],
  ["a hold reason of markup, kept as text", withHold({ reason: "<img src=x onerror=alert(1)><b>frozen</b>" })],
  ["a hold reason with a zero-width space", withHold({ reason: `release${ZERO_WIDTH_SPACE}freeze` })],
  ["a hold at the first moment", withHold({ held_at_ms: 0 })],
  ["a hold at the last moment a date can hold", withHold({ held_at_ms: MAX_DATE_MS })],
  ["a train with more open entries than it lists", { ...PINNED, open_not_listed: 3 }],
  ...ENTRY_STATES.map((state): readonly [string, unknown] => [`an entry that is ${state}`, withEntry({ state })]),
  ["an entry the owner landed", withEntry({ lander: "owner" })],
  ["an entry with a deadline", withEntry({ state: "verifying", deadline_ms: 1_800_000_000_000 })],
  ["a deadline at the last moment a date can hold", withEntry({ state: "verifying", deadline_ms: MAX_DATE_MS })],
  ["an entry with a retry note", withEntry({ state: "verifying", note: "the host did not answer" })],
  ["a removal that may have merged", withEntry({ state: "removed", reason: POSSIBLE_MERGE })],
  ["a failure with an empty reason", withEntry({ state: "failed", reason: "" })],
  ["a failure with a reason of spaces", withEntry({ state: "failed", reason: "   " })],
  ["a title of markup, kept as text", withEntry({ title: "<img src=x onerror=alert(1)><b>bold</b>" })],
  ["a title of exactly 256 bytes", withEntry({ title: "t".repeat(256) })],
  ["a title of 85 three-byte characters", withEntry({ title: "€".repeat(85) })],
  ["a title with a zero-width space", withEntry({ title: `F${ZERO_WIDTH_SPACE}ixes the login` })],
  ["a reason of exactly 1024 bytes", withEntry({ state: "failed", reason: "r".repeat(1024) })],
  ["a note of exactly 1024 bytes", withEntry({ state: "verifying", note: "n".repeat(1024) })],
  ["a head of a SHA-256 repository", withEntry({ head: "ab".repeat(32) })],
  ["120 entries", { ...PINNED, entries: entries(120) }],
  ["a landing id of 96 bytes", withEntry({ id: "l".repeat(96) })],
  ["an entry with its pull request", withEntry({ pull_request_url: "https://github.com/acme/atlas/pull/41" })],
  ...["passed", "failed", "pending"].map((checks): readonly [string, unknown] => [`an entry whose checks ${checks}`, withEntry({ checks })]),
];

for (const [name, value] of ACCEPTED) {
  test(`${name} is read`, () => {
    assert.doesNotThrow(() => readTrain(value, "atlas"));
  });
}

const REFUSED: readonly (readonly [string, unknown])[] = [
  ["a reply with an unknown field", { ...PINNED, html: "<b>x</b>" }],
  ["an entry with an unknown field", withEntry({ has_possible_merge: true })],
  ["another project's train", { ...PINNED, project_id: "studio" }],
  ["a reply with no entries", { project_id: "atlas", open_not_listed: 0 }],
  ["entries that are not a list", { ...PINNED, entries: {} }],
  ["a count of hidden entries below zero", { ...PINNED, open_not_listed: -1 }],
  ["a count of hidden entries between numbers", { ...PINNED, open_not_listed: 1.5 }],
  ["a state the engine does not write", withEntry({ state: "cleaned_up" })],
  ["an entry without its checks", withEntry({ checks: undefined })],
  ["checks the engine does not write", withEntry({ checks: "green" })],
  ["a pull request address that is not https", withEntry({ pull_request_url: "javascript:alert(1)" })],
  ["a pull request address with a line break", withEntry({ pull_request_url: `https://github.com/a${LINE_BREAK}b` })],
  ["a lander the engine does not name", withEntry({ lander: "goblin" })],
  ["a position of 0", withEntry({ position: 0 })],
  ["a position between numbers", withEntry({ position: 2.5 })],
  ["a position past the safe integers", withEntry({ position: 2 ** 53 })],
  ["a negative deadline", withEntry({ deadline_ms: -1 })],
  ["a deadline that is text", withEntry({ deadline_ms: "soon" })],
  ["a deadline past the last moment a date can hold", withEntry({ state: "verifying", deadline_ms: MAX_DATE_MS + 1 })],
  ["a deadline at the largest safe integer", withEntry({ state: "verifying", deadline_ms: Number.MAX_SAFE_INTEGER })],
  ["an empty title", withEntry({ title: "" })],
  ["a blank title", withEntry({ title: "   " })],
  ["a title of 257 bytes", withEntry({ title: "t".repeat(257) })],
  ["a title of 86 three-byte characters", withEntry({ title: "€".repeat(86) })],
  ["a title with a line break", withEntry({ title: `Login fix${LINE_BREAK}Forged` })],
  ["a title with a NUL", withEntry({ title: `Login${NUL}` })],
  ["a title with an escape", withEntry({ title: `${ESCAPE}[31mLogin` })],
  ["a title with a C1 control", withEntry({ title: `Login${NEXT_LINE}fix` })],
  ["a title that reverses its own reading", withEntry({ title: `Login ${RIGHT_TO_LEFT_OVERRIDE}xif` })],
  ["a title with a hidden isolate", withEntry({ title: `Login ${FIRST_STRONG_ISOLATE}fix` })],
  ["a title with a direction mark", withEntry({ title: `Login ${LEFT_TO_RIGHT_MARK}fix` })],
  ["a reason of 1025 bytes", withEntry({ state: "failed", reason: "r".repeat(1025) })],
  ["a reason with a line break", withEntry({ state: "failed", reason: `rejected${LINE_BREAK}forged` })],
  ["a reason with an escape", withEntry({ state: "failed", reason: `${ESCAPE}[31mrejected` })],
  ["a reason that reverses its own reading", withEntry({ state: "failed", reason: `${RIGHT_TO_LEFT_OVERRIDE}detcejer` })],
  ["a blank reason with a line break", withEntry({ state: "failed", reason: ` ${LINE_BREAK} ` })],
  ["a note of 1025 bytes", withEntry({ state: "verifying", note: "n".repeat(1025) })],
  ["a note with a tab", withEntry({ state: "verifying", note: `host${String.fromCharCode(9)}down` })],
  ["a head that is not hexadecimal", withEntry({ head: "z".repeat(40) })],
  ["a head in capitals", withEntry({ head: HEAD.toUpperCase() })],
  ["a short head", withEntry({ head: "4d4d4d4" })],
  ["a quest named with a slash", withEntry({ task_id: "a/b" })],
  ["a quest named by two dots", withEntry({ task_id: ".." })],
  ["a quest named by 129 characters", withEntry({ task_id: "q".repeat(129) })],
  ["a landing id of 97 bytes", withEntry({ id: "l".repeat(97) })],
  ["a landing id with a space", withEntry({ id: "land search" })],
  ["121 entries", { ...PINNED, entries: entries(121) }],
  ["one entry listed twice", { ...PINNED, entries: [ENTRY, ENTRY] }],
  ["two entries at one position", { ...PINNED, entries: [ENTRY, { ...ENTRY, id: "land-other" }] }],
  ["entries out of order", { ...PINNED, entries: [...PINNED.entries].reverse() }],
  ["a hold with an unknown field", withHold({ held_by: "owner" })],
  ["a hold without its reason", { ...PINNED, hold: { held_at_ms: HOLD.held_at_ms } }],
  ["a hold without its moment", { ...PINNED, hold: { reason: HOLD.reason } }],
  ["a hold that is a word", { ...PINNED, hold: "held" }],
  ["a hold that is true", { ...PINNED, hold: true }],
  ["a hold that is a list", { ...PINNED, hold: [HOLD] }],
  ["a hold reason of 1025 bytes", withHold({ reason: "h".repeat(1025) })],
  ["a hold reason of 342 three-byte characters", withHold({ reason: "€".repeat(342) })],
  ["an empty hold reason", withHold({ reason: "" })],
  ["a blank hold reason", withHold({ reason: "   " })],
  ["a hold reason that is not text", withHold({ reason: 7 })],
  ["a hold reason with a line break", withHold({ reason: `frozen${LINE_BREAK}forged` })],
  ["a hold reason with a NUL", withHold({ reason: `frozen${NUL}` })],
  ["a hold reason with an escape", withHold({ reason: `${ESCAPE}[31mfrozen` })],
  ["a hold reason with a C1 control", withHold({ reason: `frozen${NEXT_LINE}now` })],
  ["a hold reason with a tab", withHold({ reason: `frozen${String.fromCharCode(9)}now` })],
  ["a hold reason that reverses its own reading", withHold({ reason: `${RIGHT_TO_LEFT_OVERRIDE}nezorf` })],
  ["a hold reason with a hidden isolate", withHold({ reason: `frozen ${FIRST_STRONG_ISOLATE}now` })],
  ["a hold reason with a direction mark", withHold({ reason: `frozen ${LEFT_TO_RIGHT_MARK}now` })],
  ["a negative hold moment", withHold({ held_at_ms: -1 })],
  ["a hold moment between numbers", withHold({ held_at_ms: 1.5 })],
  ["a hold moment that is text", withHold({ held_at_ms: "yesterday" })],
  ["a hold moment that is null", withHold({ held_at_ms: null })],
  ["a hold moment past the last moment a date can hold", withHold({ held_at_ms: MAX_DATE_MS + 1 })],
  ["a hold moment at the largest safe integer", withHold({ held_at_ms: Number.MAX_SAFE_INTEGER })],
];

for (const [name, value] of REFUSED) {
  test(`${name} is refused whole`, () => {
    assert.throws(() => readTrain(value, "atlas"), /merge train this screen does not understand/);
  });
}

const STORED = {
  id: "land-search",
  project_id: "atlas",
  position: 6,
  task_id: "search",
  state: "removed",
  lander: "ceo",
  worktree_project_id: "task-search",
  installation_id: "12ab34cd-1234-4321-8123-0123456789ab",
  branch: "goblins/12ab34cd/search",
  base: HEAD,
  round: 1,
  updates: 2,
  returned: false,
  reviewed_fingerprint: "f".repeat(64),
  repair: null,
  fingerprint: "f".repeat(64),
  gate: {
    id: "",
    argv: ["cargo", "test"],
    resources: { memory_bytes: 2 * 1024 ** 3, cpu_slots: 1, disk_bytes: 256 * 1024 ** 2, max_processes: 512, enforcement: "admission_only" },
    priority: 0,
    environment_digest: "local-default-v1",
  },
  title: `F${ZERO_WIDTH_SPACE}ixes search ranking`,
  body: `Goblins task search, verified and reviewed.${LINE_BREAK}${LINE_BREAK}Rank exact matches first.${LINE_BREAK}`,
  evidence: null,
  head: HEAD,
  gate_id: "gate-search",
  reason: POSSIBLE_MERGE,
  away_decision: null,
  note: null,
  deadline_ms: null,
  has_possible_merge: true,
};
const withStored = (change: Record<string, unknown>) => ({ entry: { ...STORED, ...change } });

test("a removal reply in the engine's stored shape reads as the removed entry", () => {
  assert.deepEqual(readRemoval({ entry: STORED }, "land-search"), { id: "land-search", state: "removed", reason: POSSIBLE_MERGE, note: null, deadline_ms: null, has_possible_merge: true });
});

test("a plain removal reads with the engine's plain sentence", () => {
  const removed = readRemoval(withStored({ reason: "the owner removed it from the merge train", has_possible_merge: false }), "land-search");
  assert.equal(removed.reason, "the owner removed it from the merge train");
  assert.equal(removed.has_possible_merge, false);
});

const REFUSED_REMOVALS: readonly (readonly [string, unknown, RegExp])[] = [
  ["a reply with an unknown field", { entry: STORED, url: "https://example.org/" }, /removal this screen does not understand/],
  ["a reply with no entry", {}, /removal this screen does not understand/],
  ["an entry with an unknown field", withStored({ html: "<b>x</b>" }), /removal this screen does not understand/],
  ["an invalid installation", withStored({ installation_id: "unknown" }), /removal this screen does not understand/],
  ["an entry without its possible merge flag", { entry: Object.fromEntries(Object.entries(STORED).filter(([key]) => key !== "has_possible_merge")) }, /removal this screen does not understand/],
  ["a gate with an unknown field", withStored({ gate: { ...STORED.gate, shell: "sh" } }), /removal this screen does not understand/],
  ["resources with an unknown field", withStored({ gate: { ...STORED.gate, resources: { ...STORED.gate.resources, gpus: 1 } } }), /removal this screen does not understand/],
  ["a body past 64 KiB", withStored({ body: "b".repeat(64 * 1024 + 1) }), /removal this screen does not understand/],
  ["evidence past 4000 bytes", withStored({ evidence: "e".repeat(4001) }), /removal this screen does not understand/],
  ["a reason with a line break", withStored({ reason: `removed${LINE_BREAK}forged` }), /removal this screen does not understand/],
  ["a title that reverses its own reading", withStored({ title: `${RIGHT_TO_LEFT_OVERRIDE}hcraes` }), /removal this screen does not understand/],
  ["another entry", withStored({ id: "land-docs" }), /another entry than the one removed/],
  ["an entry that is still uncertain", withStored({ state: "uncertain" }), /another entry than the one removed/],
  ["a deadline past the last moment a date can hold", withStored({ deadline_ms: MAX_DATE_MS + 1 }), /removal this screen does not understand/],
];

for (const [name, value, message] of REFUSED_REMOVALS) {
  test(`${name} is refused as a removal`, () => {
    assert.throws(() => readRemoval(value, "land-search"), message);
  });
}

type Call = { path: string; options: RequestInit };

async function withResponse<Result>(response: () => Response, run: (calls: Call[]) => Promise<Result>): Promise<Result> {
  const calls: Call[] = [];
  const original = globalThis.fetch;
  globalThis.fetch = async (input, options) => {
    calls.push({ path: String(input), options: options ?? {} });
    return response();
  };
  try {
    return await run(calls);
  } finally {
    globalThis.fetch = original;
  }
}

test("a project's train is asked for by the project with the owner's header", async () => {
  await withResponse(
    () => new Response(JSON.stringify(PINNED)),
    async (calls) => {
      const train = await createMergeTrainClient(OWNER).train("atlas");
      assert.equal(calls[0].path, "/v2/merge-train?project=atlas");
      assert.equal(calls[0].options.method, "GET");
      assert.equal(new Headers(calls[0].options.headers).get("X-Goblins-Token"), OWNER);
      assert.equal(train.entries.length, PINNED.entries.length);
    },
  );
});

test("a project id is written into the address as one encoded value", async () => {
  await withResponse(
    () => new Response(JSON.stringify({ project_id: "a.b_c-d", entries: [], open_not_listed: 0 })),
    async (calls) => {
      await createMergeTrainClient(OWNER).train("a.b_c-d");
      assert.equal(calls[0].path, "/v2/merge-train?project=a.b_c-d");
    },
  );
});

for (const status of [404, 405, 501]) {
  test(`a train from an engine that answers ${status} fails with that status`, async () => {
    await withResponse(
      () => new Response("", { status }),
      async () => {
        await assert.rejects(createMergeTrainClient(OWNER).train("atlas"), (error: unknown) => error instanceof ApiError && error.status === status);
      },
    );
  });
}

for (const reason of [HOLD.reason, null]) {
  const action = reason === null ? "release" : "hold";
  test(`a train ${action} goes only to the selected project`, async () => {
    const hold = reason === null ? null : HOLD;
    await withResponse(
      () => new Response(JSON.stringify({ hold })),
      async (calls) => {
        const reply = await createMergeTrainClient(OWNER).setHold("atlas", reason);
        assert.deepEqual(reply, hold);
        assert.equal(calls.length, 1);
        assert.equal(calls[0].path, `/v2/projects/atlas/merge-train/${action}`);
        assert.equal(calls[0].options.method, "POST");
        assert.equal(new Headers(calls[0].options.headers).get("X-Goblins-Token"), OWNER);
        assert.deepEqual(JSON.parse(String(calls[0].options.body)), reason === null ? {} : { reason });
      },
    );
  });

  test(`a train ${action} needs the controller to confirm the requested state`, async () => {
    await withResponse(
      () => new Response(JSON.stringify({ hold: reason === null ? HOLD : null })),
      async () => {
        await assert.rejects(createMergeTrainClient(OWNER).setHold("atlas", reason), /did not confirm/);
      },
    );
  });
}

for (const reason of [" ", "a\nb", RIGHT_TO_LEFT_OVERRIDE, "é".repeat(513)]) {
  test(`an invalid ${reason.length}-character reason never reaches the controller (${reason.charCodeAt(0)})`, async () => {
    await withResponse(
      () => new Response(),
      async (calls) => {
        await assert.rejects(createMergeTrainClient(OWNER).setHold("atlas", reason), /reason/);
        assert.equal(calls.length, 0);
      },
    );
  });
}

test("a removal is sent to the entry's own route with an empty body", async () => {
  await withResponse(
    () => new Response(JSON.stringify({ entry: STORED })),
    async (calls) => {
      const removed = await createMergeTrainClient(OWNER).remove("land-search");
      assert.equal(calls[0].path, "/v2/merge-train/land-search/remove");
      assert.equal(calls[0].options.method, "POST");
      assert.equal(new Headers(calls[0].options.headers).get("X-Goblins-Token"), OWNER);
      assert.deepEqual(JSON.parse(String(calls[0].options.body)), {});
      assert.equal(removed.reason, POSSIBLE_MERGE);
    },
  );
});

test("a removal the engine refuses fails with the engine's own sentence", async () => {
  const refusal = "Removing a merge train entry is the owner's alone, and while Away is on or its switch cannot be read Goblins does not do it; the owner turns Away off first";
  await withResponse(
    () => new Response(JSON.stringify({ error: refusal }), { status: 409 }),
    async () => {
      await assert.rejects(createMergeTrainClient(OWNER).remove("land-search"), (error: unknown) => error instanceof ApiError && error.status === 409 && error.message === refusal);
    },
  );
});
