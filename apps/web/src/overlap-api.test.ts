import assert from "node:assert/strict";
import test from "node:test";
import { ApiError } from "./client.ts";
import { createOverlapClient, decisionReason, readDecidedOverlap, readEdits } from "./overlap-api.ts";
import { questPlanSchema } from "./settings-api.ts";

const OWNER = ["owner", "pass"].join("-");
const LINE_BREAK = String.fromCharCode(10);
const NUL = String.fromCharCode(0);
const NEXT_LINE = String.fromCharCode(0x85);
const RIGHT_TO_LEFT_OVERRIDE = String.fromCharCode(0x202e);
const FIRST_STRONG_ISOLATE = String.fromCharCode(0x2068);

const UNDECIDED = {
  id: "overlap-session",
  project_id: "atlas",
  path: "src/auth/session.rs",
  quests: [
    { task_id: "login-fix", whole_file: false, lines: [{ first_line: 40, line_count: 13 }] },
    { task_id: "remember-me", whole_file: false, lines: [{ first_line: 44, line_count: 17 }] },
  ],
  margin_lines: 3,
  detected_at_ms: 2_000,
  decision: null,
};
const DECIDED = { ...UNDECIDED, id: "overlap-refresh", decision: { continues: "login-fix", decided_by: "ceo", reason: "The timeout fix is nearly reviewed", decided_at_ms: 3_000 } };
const EDITS = {
  task_id: "login-fix",
  observed_at_ms: 1_000,
  observed_by_chat_id: "pip-chat",
  is_incomplete: false,
  incomplete_reason: null,
  files: [
    { path: "src/auth/session.rs", whole_file: false, lines: [{ first_line: 40, line_count: 13 }, { first_line: 88, line_count: 0 }] },
    { path: "src/auth/refresh.rs", whole_file: true, lines: [] },
  ],
  reported: [{ path: "docs/auth.md", chat_id: "pip-chat", reported_at_ms: 900 }],
  overlaps: [UNDECIDED, DECIDED],
};

const withFile = (change: Record<string, unknown>) => ({ ...EDITS, files: [{ ...EDITS.files[0], ...change }] });
const withOverlap = (change: Record<string, unknown>) => ({ ...EDITS, overlaps: [{ ...UNDECIDED, ...change }] });
const withDecision = (change: Record<string, unknown>) => ({ ...EDITS, overlaps: [{ ...DECIDED, decision: { ...DECIDED.decision, ...change } }] });
const files = (count: number) => Array.from({ length: count }, (_, index) => ({ path: `src/file-${index}.rs`, whole_file: true, lines: [] }));
const ranges = (count: number) => Array.from({ length: count }, (_, index) => ({ first_line: index * 10 + 1, line_count: 2 }));

test("a record in the engine's shape reads whole", () => {
  assert.deepEqual(readEdits(EDITS, "login-fix"), EDITS);
});

const ACCEPTED: readonly (readonly [string, unknown, (read: ReturnType<typeof readEdits>) => void])[] = [
  ["a record from an engine that does not write why it is incomplete", { ...EDITS, incomplete_reason: undefined }, (read) => assert.equal(read.incomplete_reason, null)],
  ["an incomplete record with its reason", { ...EDITS, is_incomplete: true, incomplete_reason: "git did not answer in time" }, (read) => assert.equal(read.incomplete_reason, "git did not answer in time")],
  ["a record the engine has not observed yet", { ...EDITS, observed_at_ms: null, observed_by_chat_id: null, files: [], reported: [], overlaps: [] }, (read) => assert.equal(read.observed_at_ms, null)],
  ["a path of markup, kept as text", withFile({ path: "<img src=x onerror=alert(1)>.rs" }), (read) => assert.equal(read.files[0].path, "<img src=x onerror=alert(1)>.rs")],
  ["a path of 4096 bytes", withFile({ path: "a".repeat(4096) }), (read) => assert.equal(read.files[0].path.length, 4096)],
  ["a reason of exactly 512 bytes", withDecision({ reason: "r".repeat(512) }), (read) => assert.equal(read.overlaps[0].decision?.reason.length, 512)],
  ["a reason of 170 three-byte characters", withDecision({ reason: "€".repeat(170) }), (read) => assert.equal(read.overlaps[0].decision?.reason.length, 170)],
  ["512 files of 64 ranges", { ...EDITS, files: files(512).map((file) => ({ ...file, whole_file: false, lines: ranges(64) })) }, (read) => assert.equal(read.files.length, 512)],
  ["an insertion before the first line", withFile({ lines: [{ first_line: 1, line_count: 0 }] }), (read) => assert.deepEqual(read.files[0].lines, [{ first_line: 1, line_count: 0 }])],
];

for (const [name, value, check] of ACCEPTED) {
  test(`${name} is read`, () => {
    check(readEdits(value, "login-fix"));
  });
}

const REFUSED: readonly (readonly [string, unknown])[] = [
  ["a record with an unknown field", { ...EDITS, html: "<b>x</b>" }],
  ["a file with an unknown field", withFile({ url: "https://example.org/" })],
  ["a range with an unknown field", withFile({ lines: [{ first_line: 1, line_count: 1, last_line: 1 }] })],
  ["a report with an unknown field", { ...EDITS, reported: [{ ...EDITS.reported[0], verified: true }] }],
  ["an overlap with an unknown field", withOverlap({ note: "x" })],
  ["an overlap quest with an unknown field", withOverlap({ quests: [{ ...UNDECIDED.quests[0], title: "x" }, UNDECIDED.quests[1]] })],
  ["a decision with an unknown field", withDecision({ by_name: "x" })],
  ["another quest's record", { ...EDITS, task_id: "remember-me" }],
  ["an overlap this quest is not part of", withOverlap({ quests: [{ ...UNDECIDED.quests[0], task_id: "token-cleanup" }, UNDECIDED.quests[1]] })],
  ["an overlap of a quest with itself", withOverlap({ quests: [UNDECIDED.quests[0], UNDECIDED.quests[0]] })],
  ["an overlap of three quests", withOverlap({ quests: [...UNDECIDED.quests, { ...UNDECIDED.quests[1], task_id: "token-cleanup" }] })],
  ["a decision for a quest outside the overlap", withDecision({ continues: "token-cleanup" })],
  ["a decision by someone else", withDecision({ decided_by: "goblin" })],
  ["a decision with no reason", withDecision({ reason: "" })],
  ["a decision with a blank reason", withDecision({ reason: "   " })],
  ["a reason of 513 bytes", withDecision({ reason: "r".repeat(513) })],
  ["a reason of 171 three-byte characters", withDecision({ reason: "€".repeat(171) })],
  ["a reason with a line break", withDecision({ reason: `Keep the fix${LINE_BREAK}Drop the other` })],
  ["a reason that reverses its own reading", withDecision({ reason: `fix ${RIGHT_TO_LEFT_OVERRIDE}kcab` })],
  ["an incomplete reason with a line break", { ...EDITS, is_incomplete: true, incomplete_reason: `cut${LINE_BREAK}here` }],
  ["an incomplete reason of 513 bytes", { ...EDITS, is_incomplete: true, incomplete_reason: "r".repeat(513) }],
  ["an incomplete flag that is text", { ...EDITS, is_incomplete: "yes" }],
  ["an empty path", withFile({ path: "" })],
  ["a blank path", withFile({ path: "  " })],
  ["a path of 4097 bytes", withFile({ path: "a".repeat(4097) })],
  ["a path with a line break", withFile({ path: `src/a.rs${LINE_BREAK}src/b.rs` })],
  ["a path with a NUL", withFile({ path: `src/a.rs${NUL}` })],
  ["a path with a C1 control", withFile({ path: `src/a${NEXT_LINE}.rs` })],
  ["a path that reverses its own reading", withFile({ path: `src/${RIGHT_TO_LEFT_OVERRIDE}sr.exe` })],
  ["a path with a hidden isolate", withFile({ path: `src/${FIRST_STRONG_ISOLATE}a.rs` })],
  ["an overlap path with a line break", withOverlap({ path: `src/a.rs${LINE_BREAK}` })],
  ["a reported path with a line break", { ...EDITS, reported: [{ ...EDITS.reported[0], path: `docs${LINE_BREAK}auth.md` }] }],
  ["a line numbered 0", withFile({ lines: [{ first_line: 0, line_count: 1 }] })],
  ["a negative line count", withFile({ lines: [{ first_line: 1, line_count: -1 }] })],
  ["a line between lines", withFile({ lines: [{ first_line: 1.5, line_count: 1 }] })],
  ["a line past ten million", withFile({ lines: [{ first_line: 10_000_001, line_count: 1 }] })],
  ["a whole-file flag that is text", withFile({ whole_file: "yes" })],
  ["513 files", { ...EDITS, files: files(513) }],
  ["65 ranges in a file", withFile({ lines: ranges(65) })],
  ["65 ranges in an overlap", withOverlap({ quests: [{ ...UNDECIDED.quests[0], lines: ranges(65) }, UNDECIDED.quests[1]] })],
  ["513 reports", { ...EDITS, reported: Array.from({ length: 513 }, () => EDITS.reported[0]) }],
  ["513 overlaps", { ...EDITS, overlaps: Array.from({ length: 513 }, (_, index) => ({ ...UNDECIDED, id: `overlap-${index}` })) }],
  ["one path listed twice", { ...EDITS, files: [EDITS.files[0], EDITS.files[0]] }],
  ["one overlap listed twice", { ...EDITS, overlaps: [UNDECIDED, UNDECIDED] }],
  ["a margin of 1001 lines", withOverlap({ margin_lines: 1001 })],
  ["a negative observation time", { ...EDITS, observed_at_ms: -1 }],
  ["a chat named with a slash", { ...EDITS, observed_by_chat_id: "a/b" }],
  ["a quest named by two dots", withOverlap({ quests: [UNDECIDED.quests[0], { ...UNDECIDED.quests[1], task_id: ".." }] })],
  ["a quest named by 129 characters", withOverlap({ quests: [UNDECIDED.quests[0], { ...UNDECIDED.quests[1], task_id: "q".repeat(129) }] })],
  ["files that are not a list", { ...EDITS, files: {} }],
];

for (const [name, value] of REFUSED) {
  test(`${name} is refused whole`, () => {
    assert.throws(() => readEdits(value, "login-fix"), /changes this screen does not understand/);
  });
}

test("a decision reply in the engine's shape reads as the overlap it decided", () => {
  assert.deepEqual(readDecidedOverlap({ overlap: DECIDED }, "overlap-refresh", "login-fix"), DECIDED);
});

const REFUSED_DECISIONS: readonly (readonly [string, unknown, RegExp])[] = [
  ["a reply with an unknown field", { overlap: DECIDED, note: "x" }, /decision this screen does not understand/],
  ["a reply with no overlap", {}, /decision this screen does not understand/],
  ["another overlap", { overlap: { ...DECIDED, id: "overlap-tokens" } }, /another decision than the one sent/],
  ["an overlap still undecided", { overlap: { ...DECIDED, decision: null } }, /another decision than the one sent/],
  ["a decision for the other quest", { overlap: { ...DECIDED, decision: { ...DECIDED.decision, continues: "remember-me" } } }, /another decision than the one sent/],
];

for (const [name, value, message] of REFUSED_DECISIONS) {
  test(`${name} is refused as a decision`, () => {
    assert.throws(() => readDecidedOverlap(value, "overlap-refresh", "login-fix"), message);
  });
}

const REASONS: readonly (readonly [string, string, string | null])[] = [
  ["a short reason", "Keep the fix", "Keep the fix"],
  ["a reason with spaces around it", "  Keep the fix  ", "Keep the fix"],
  ["no reason", "", null],
  ["a blank reason", "   ", null],
  ["a reason of 513 bytes", "r".repeat(513), null],
  ["a reason with a tab", `Keep${String.fromCharCode(9)}the fix`, null],
  ["a reason that reverses its own reading", `Keep ${RIGHT_TO_LEFT_OVERRIDE}xif`, null],
];

for (const [name, typed, sent] of REASONS) {
  test(`${name} is ${sent === null ? "not sent" : "sent trimmed"}`, () => {
    assert.equal(decisionReason(typed), sent);
  });
}

const NODE = { id: "banner", task_id: "session-banner", project_id: "atlas", title: "Session expiry banner", phase: "pending", reason: "waiting for quest login-fix" };
const planWith = (change: Record<string, unknown>) => ({ id: "plan-auth", runs: [{ nodes: [{ ...NODE, ...change }] }] });
const nodeOf = (change: Record<string, unknown>) => questPlanSchema.parse(planWith(change)).runs[0].nodes[0];

const NODES: readonly (readonly [string, Record<string, unknown>])[] = [
  ["no assignment and nothing waited for", {}],
  ["an assignment and a wait written as null", { assignment: null, waits_for: null }],
  ["a new session", { assignment: { choice: "new", reason: "No running quest touches it" } }],
  ["a new session with no quest behind it", { assignment: { choice: "new", behind: null, reason: "No running quest touches it" } }],
  ["a join", { assignment: { choice: "join", behind: "login-fix", reason: "Pip has the session open" }, waits_for: "login-fix" }],
  ["a queue", { assignment: { choice: "queue", behind: "login-fix", reason: "The banner reads the timeout" }, waits_for: "login-fix" }],
];

for (const [name, change] of NODES) {
  test(`a plan node with ${name} is read`, () => {
    assert.deepEqual(nodeOf(change), { ...NODE, ...change });
  });
}

const REFUSED_NODES: readonly (readonly [string, Record<string, unknown>])[] = [
  ["a join behind no quest", { assignment: { choice: "join", reason: "x" } }],
  ["a queue behind no quest", { assignment: { choice: "queue", behind: null, reason: "x" } }],
  ["a new session behind a quest", { assignment: { choice: "new", behind: "login-fix", reason: "x" } }],
  ["a choice the engine does not make", { assignment: { choice: "merge", behind: "login-fix", reason: "x" } }],
  ["an assignment with an unknown field", { assignment: { choice: "new", reason: "x", score: 3 } }],
  ["an assignment with no reason", { assignment: { choice: "new", reason: "" } }],
  ["a reason with a line break", { assignment: { choice: "new", reason: `one${LINE_BREAK}two` } }],
  ["a reason of 513 bytes", { assignment: { choice: "new", reason: "r".repeat(513) } }],
  ["a reason that reverses its own reading", { assignment: { choice: "new", reason: `${RIGHT_TO_LEFT_OVERRIDE}x` } }],
  ["a wait for a quest named with a slash", { waits_for: "a/b" }],
  ["a wait for an empty name", { waits_for: "" }],
];

for (const [name, change] of REFUSED_NODES) {
  test(`a plan node with ${name} is refused`, () => {
    assert.equal(questPlanSchema.safeParse(planWith(change)).success, false);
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

test("a quest's changes are asked for by its id with the owner's header", async () => {
  await withResponse(
    () => new Response(JSON.stringify(EDITS)),
    async (calls) => {
      const read = await createOverlapClient(OWNER).edits("login-fix");
      assert.equal(calls[0].path, "/v2/tasks/login-fix/edits");
      assert.equal(calls[0].options.method, "GET");
      assert.equal(new Headers(calls[0].options.headers).get("X-Goblins-Token"), OWNER);
      assert.equal(read.files.length, 2);
    },
  );
});

for (const status of [404, 405, 501]) {
  test(`changes from an engine that answers ${status} fail with that status`, async () => {
    await withResponse(
      () => new Response("", { status }),
      async () => {
        await assert.rejects(createOverlapClient(OWNER).edits("login-fix"), (error: unknown) => error instanceof ApiError && error.status === status);
      },
    );
  });
}

test("a decision is sent as the quest that continues and the reason, and nothing else", async () => {
  await withResponse(
    () => new Response(JSON.stringify({ overlap: DECIDED })),
    async (calls) => {
      const decided = await createOverlapClient(OWNER).decide("overlap-refresh", "login-fix", "The timeout fix is nearly reviewed");
      assert.equal(calls[0].path, "/v2/portfolio/overlaps/overlap-refresh/decide");
      assert.equal(calls[0].options.method, "POST");
      assert.equal(new Headers(calls[0].options.headers).get("X-Goblins-Token"), OWNER);
      assert.deepEqual(JSON.parse(String(calls[0].options.body)), { continues: "login-fix", reason: "The timeout fix is nearly reviewed" });
      assert.equal(decided.decision?.decided_by, "ceo");
    },
  );
});

test("a decision the engine refuses fails with the engine's own sentence", async () => {
  await withResponse(
    () => new Response(JSON.stringify({ error: "this overlap was already decided: Login timeout fix continues" }), { status: 409 }),
    async () => {
      await assert.rejects(
        createOverlapClient(OWNER).decide("overlap-refresh", "remember-me", "Remember me first"),
        (error: unknown) => error instanceof ApiError && error.status === 409 && error.message === "this overlap was already decided: Login timeout fix continues",
      );
    },
  );
});
