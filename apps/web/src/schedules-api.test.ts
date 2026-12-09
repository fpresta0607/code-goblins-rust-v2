import assert from "node:assert/strict";
import test from "node:test";
import { ApiError } from "./client.ts";
import { createSchedulesClient, type ScheduleEntry } from "./schedules-api.ts";

type Call = { path: string; options: RequestInit };

async function withResponses<Result>(responses: readonly { status?: number; body: unknown }[], run: (calls: Call[]) => Promise<Result>): Promise<Result> {
  const calls: Call[] = [];
  const original = globalThis.fetch;
  globalThis.fetch = async (input, options) => {
    const response = responses[calls.length] ?? responses[responses.length - 1];
    calls.push({ path: String(input), options: options ?? {} });
    return new Response(JSON.stringify(response.body), { status: response.status ?? 200 });
  };
  try {
    return await run(calls);
  } finally {
    globalThis.fetch = original;
  }
}

const OWNER = ["owner", "pass"].join("-");
const HOUR_MS = 3_600_000;
const DUE = Date.UTC(2027, 0, 15, 8, 0);
const RUN = { due_at_ms: DUE, state: "handed", missed_due_at_ms: [DUE - HOUR_MS, DUE], missed_count: 2, started_at_ms: DUE + 5_000, settled_at_ms: DUE + 9_000 };
const NIGHTLY = {
  id: "nightly-audit",
  project_id: "atlas",
  title: "Nightly audit",
  ask: "Audit the open pull requests.",
  timing: { kind: "every", first_at_ms: DUE - 24 * HOUR_MS, interval_seconds: 86_400 },
  revision: 3,
  is_paused: false,
  next_due_at_ms: DUE + 24 * HOUR_MS,
  last_run: RUN,
  created_at_ms: DUE - 48 * HOUR_MS,
  updated_at_ms: DUE,
};
const RELEASE = { ...NIGHTLY, id: "release-notes", title: "Release notes", timing: { kind: "once", at_ms: DUE }, revision: 1, is_paused: true, next_due_at_ms: null, last_run: null };
const ENTRY: ScheduleEntry = { project_id: "atlas", title: "Nightly audit", ask: "Audit the open pull requests.", timing: { kind: "every", first_at_ms: DUE, interval_seconds: 86_400 } };
const sent = (call: Call): unknown => JSON.parse(String(call.options.body));

test("the schedules are read with the owner's header and kept as the engine reported them", async () => {
  await withResponses([{ body: { schedules: [{ ...NIGHTLY, extra: "dropped" }, RELEASE] } }], async (calls) => {
    const schedules = await createSchedulesClient(OWNER).schedules();
    assert.equal(calls[0].path, "/v2/schedules");
    assert.equal(calls[0].options.method, "GET");
    assert.equal(new Headers(calls[0].options.headers).get("X-Goblins-Token"), OWNER);
    assert.deepEqual(schedules, [NIGHTLY, RELEASE]);
  });
});

const changed = (change: Record<string, unknown>) => ({ schedules: [{ ...NIGHTLY, ...change }] });
const withRun = (change: Record<string, unknown>) => changed({ last_run: { ...RUN, ...change } });

const REFUSED_LISTS: readonly (readonly [string, unknown])[] = [
  ["no list", {}],
  ["two schedules under one id", { schedules: [NIGHTLY, NIGHTLY] }],
  ["a schedule without an id", changed({ id: "" })],
  ["a schedule without a title", changed({ title: "" })],
  ["a schedule without an ask", changed({ ask: "" })],
  ["a schedule without a project", changed({ project_id: undefined })],
  ["a timing of a kind this screen does not know", changed({ timing: { kind: "cron", at: "0 8 * * *" } })],
  ["a recurrence without an interval", changed({ timing: { kind: "every", first_at_ms: DUE } })],
  ["a recurrence shorter than a minute", changed({ timing: { kind: "every", first_at_ms: DUE, interval_seconds: 30 } })],
  ["a due time written as text", changed({ next_due_at_ms: "2027-01-15" })],
  ["a revision of zero", changed({ revision: 0 })],
  ["a pause written as text", changed({ is_paused: "no" })],
  ["a run in a state this screen does not know", withRun({ state: "retried" })],
  ["a run that lists more missed due times than it counts", withRun({ missed_count: 1 })],
  ["a run without its due time", withRun({ due_at_ms: undefined })],
];

for (const [name, body] of REFUSED_LISTS) {
  test(`a list with ${name} is refused whole`, async () => {
    await withResponses([{ body }], async () => {
      await assert.rejects(createSchedulesClient(OWNER).schedules(), /does not understand/);
    });
  });
}

test("a schedule is created under the id it was given, with its project, words and timing alone", async () => {
  await withResponses([{ body: { schedule: { ...NIGHTLY, revision: 1, last_run: null } } }], async (calls) => {
    const schedule = await createSchedulesClient(OWNER).create("nightly-audit", ENTRY);
    assert.equal(calls[0].path, "/v2/schedules");
    assert.equal(calls[0].options.method, "POST");
    assert.deepEqual(sent(calls[0]), { id: "nightly-audit", ...ENTRY });
    assert.equal(schedule.revision, 1);
  });
});

test("an edit names the revision it was made from", async () => {
  await withResponses([{ body: { schedule: { ...NIGHTLY, revision: 4 } } }], async (calls) => {
    const schedule = await createSchedulesClient(OWNER).edit("nightly-audit", 3, ENTRY);
    assert.equal(calls[0].path, "/v2/schedules/nightly-audit/edit");
    assert.equal(calls[0].options.method, "POST");
    assert.deepEqual(sent(calls[0]), { expected_revision: 3, ...ENTRY });
    assert.equal(schedule.revision, 4);
  });
});

for (const action of ["pause", "resume"] as const) {
  test(`a ${action} carries an empty body to the schedule's own address`, async () => {
    await withResponses([{ body: { schedule: { ...NIGHTLY, id: "nightly audit", is_paused: action === "pause" } } }], async (calls) => {
      const schedule = await createSchedulesClient(OWNER)[action]("nightly audit");
      assert.equal(calls[0].path, `/v2/schedules/nightly%20audit/${action}`);
      assert.equal(calls[0].options.method, "POST");
      assert.deepEqual(sent(calls[0]), {});
      assert.equal(schedule.is_paused, action === "pause");
    });
  });
}

test("a removal says whether a run was still in progress", async () => {
  await withResponses([{ body: { deleted: { id: "nightly-audit", is_run_in_progress: true } } }], async (calls) => {
    const deleted = await createSchedulesClient(OWNER).remove("nightly-audit");
    assert.equal(calls[0].path, "/v2/schedules/nightly-audit/delete");
    assert.equal(calls[0].options.method, "POST");
    assert.deepEqual(sent(calls[0]), {});
    assert.deepEqual(deleted, { id: "nightly-audit", is_run_in_progress: true });
  });
});

test("a reply about another schedule than the one asked for is refused", async () => {
  await withResponses([{ body: { schedule: RELEASE } }], async () => {
    await assert.rejects(createSchedulesClient(OWNER).pause("nightly-audit"), /does not understand/);
  });
  await withResponses([{ body: { deleted: { id: "release-notes", is_run_in_progress: false } } }], async () => {
    await assert.rejects(createSchedulesClient(OWNER).remove("nightly-audit"), /does not understand/);
  });
});

test("the engine's refusal reaches the owner in its own words with its status", async () => {
  const refusal = "schedule nightly-audit was changed since revision 2; read it again";
  await withResponses([{ status: 409, body: { error: refusal } }], async () => {
    await assert.rejects(createSchedulesClient(OWNER).edit("nightly-audit", 2, ENTRY), (error: unknown) => error instanceof ApiError && error.status === 409 && error.message === refusal);
  });
});
