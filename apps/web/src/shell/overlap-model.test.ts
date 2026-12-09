import assert from "node:assert/strict";
import test from "node:test";
import type { OverlapRecord, QuestEdits } from "../overlap-api.ts";
import type { QuestPlan } from "../settings-api.ts";
import {
  assignmentView,
  continueChoices,
  editsView,
  isHeld,
  MAX_FILES_SHOWN,
  MAX_OVERLAPS_SHOWN,
  MAX_PATH_SHOWN,
  MAX_REPORTED_SHOWN,
  planNodeFor,
  rangesText,
  shownPath,
  waitsForView,
  withDecidedOverlap,
} from "./overlap-model.ts";

type PlanNode = QuestPlan["runs"][number]["nodes"][number];

const TITLES: ReadonlyMap<string, string> = new Map([
  ["login-fix", "Login timeout fix"],
  ["remember-me", "Remember me"],
]);
const GOBLINS: ReadonlyMap<string, string> = new Map([["pip-chat", "Pip"]]);

const node = (change: Partial<PlanNode> = {}): PlanNode => ({ id: "banner", task_id: "session-banner", project_id: "atlas", title: "Session expiry banner", phase: "pending", reason: null, ...change });

const HELD_CASES: readonly (readonly [string | null | undefined, boolean])[] = [
  ["held before its next step: its edits meet those of Login timeout fix", true],
  ["held before its next step:", true],
  ["Held before its next step: written another way", false],
  ["waiting for quest login-fix", false],
  ["Waiting for 2 GiB of available capacity.", false],
  ["", false],
  [null, false],
  [undefined, false],
];

for (const [reason, expected] of HELD_CASES) {
  test(`${JSON.stringify(reason)} ${expected ? "is" : "is not"} a hold`, () => {
    assert.equal(isHeld(reason), expected);
  });
}

test("a quest's plan node is the latest one that names it", () => {
  const earlier = node({ task_id: "login-fix", reason: "earlier" });
  const later = node({ task_id: "login-fix", reason: "later" });
  const plans: QuestPlan[] = [
    { id: "plan-a", runs: [{ nodes: [earlier] }] },
    { id: "plan-b", runs: [{ nodes: [node()] }, { nodes: [later] }] },
  ];
  assert.equal(planNodeFor("login-fix", plans), later);
  assert.equal(planNodeFor("token-cleanup", plans), null);
});

const ASSIGNMENTS: readonly (readonly [string, PlanNode | null, ReturnType<typeof assignmentView>])[] = [
  ["no node", null, null],
  ["a node the CEO gave no choice", node(), null],
  ["a node assigned null", node({ assignment: null }), null],
  ["a new session", node({ assignment: { choice: "new", reason: "Nothing else touches it" } }), { choice: "new", behind: null, reason: "Nothing else touches it" }],
  [
    "a queue behind a quest the web knows",
    node({ assignment: { choice: "queue", behind: "login-fix", reason: "The banner reads the timeout" } }),
    { choice: "queue", behind: { taskId: "login-fix", title: "Login timeout fix" }, reason: "The banner reads the timeout" },
  ],
  [
    "a join to a quest the web does not know",
    node({ assignment: { choice: "join", behind: "checkout-7", reason: "Same session" } }),
    { choice: "join", behind: { taskId: "checkout-7", title: null }, reason: "Same session" },
  ],
];

for (const [name, planNode, expected] of ASSIGNMENTS) {
  test(`the CEO's choice for ${name}`, () => {
    assert.deepEqual(assignmentView(planNode, TITLES), expected);
  });
}

test("a node that waits names the quest it waits for, by its title where the web knows it", () => {
  assert.equal(waitsForView(node(), TITLES), null);
  assert.equal(waitsForView(node({ waits_for: null }), TITLES), null);
  assert.equal(waitsForView(null, TITLES), null);
  assert.deepEqual(waitsForView(node({ waits_for: "login-fix", reason: "waiting for quest login-fix" }), TITLES), { taskId: "login-fix", title: "Login timeout fix" });
  assert.deepEqual(waitsForView(node({ waits_for: "checkout-7" }), TITLES), { taskId: "checkout-7", title: null });
});

const range = (first_line: number, line_count: number) => ({ first_line, line_count });
const RANGES: readonly (readonly [string, boolean, ReturnType<typeof range>[], string])[] = [
  ["the whole file", true, [range(1, 3)], "Whole file"],
  ["no lines", false, [], "No lines"],
  ["one line", false, [range(12, 1)], "Line 12"],
  ["lines inserted before one", false, [range(7, 0)], "Before line 7"],
  ["one range", false, [range(40, 13)], "Lines 40-52"],
  ["ranges, a line and an insertion", false, [range(40, 13), range(88, 1), range(120, 0)], "Lines 40-52, 88, before 120"],
  ["six ranges", false, [1, 2, 3, 4, 5, 6].map((index) => range(index * 10, 2)), "Lines 10-11, 20-21, 30-31, 40-41, 50-51, 60-61"],
  ["eight ranges", false, [1, 2, 3, 4, 5, 6, 7, 8].map((index) => range(index * 10, 2)), "Lines 10-11, 20-21, 30-31, 40-41, 50-51, 60-61 and 2 more"],
];

for (const [name, wholeFile, lines, expected] of RANGES) {
  test(`${name} reads as ${expected}`, () => {
    assert.equal(rangesText({ whole_file: wholeFile, lines }), expected);
  });
}

test("a long path keeps its end, where the file's name is, and says it was cut", () => {
  assert.equal(shownPath("src/auth/session.rs"), "src/auth/session.rs");
  const long = `${"deep/".repeat(60)}session.rs`;
  const shown = shownPath(long);
  assert.equal(Array.from(shown).length, MAX_PATH_SHOWN);
  assert.ok(shown.startsWith("…") && shown.endsWith("/session.rs"));
  assert.equal(shownPath("a".repeat(MAX_PATH_SHOWN)), "a".repeat(MAX_PATH_SHOWN));
});

const quests = (first: string, second: string): OverlapRecord["quests"] => [
  { task_id: first, whole_file: false, lines: [range(40, 13)] },
  { task_id: second, whole_file: true, lines: [] },
];
const overlap = (id: string, decision: OverlapRecord["decision"], first = "remember-me", second = "login-fix"): OverlapRecord => ({
  id,
  project_id: "atlas",
  path: `src/${id}.rs`,
  quests: quests(first, second),
  margin_lines: 3,
  detected_at_ms: 1,
  decision,
});
const decided = (continues: string, decided_by: "ceo" | "owner") => ({ continues, decided_by, reason: `${decided_by} chose`, decided_at_ms: 2 });

test("the owner may name either quest of an undecided overlap, the other quest of one the CEO decided, and none once the owner decided", () => {
  assert.deepEqual(continueChoices(overlap("open", null)), ["remember-me", "login-fix"]);
  assert.deepEqual(continueChoices(overlap("ceo", decided("login-fix", "ceo"))), ["remember-me"]);
  assert.deepEqual(continueChoices(overlap("owner", decided("login-fix", "owner"))), []);
});

const edits = (change: Partial<QuestEdits> = {}): QuestEdits => ({
  task_id: "login-fix",
  observed_at_ms: 1,
  observed_by_chat_id: "pip-chat",
  is_incomplete: false,
  incomplete_reason: null,
  files: [],
  reported: [],
  overlaps: [],
  ...change,
});
const file = (index: number) => ({ path: `src/file-${index}.rs`, whole_file: false, lines: [range(index + 1, 1)] });

test("the changes show at most twelve files and count the rest", () => {
  const view = editsView(edits({ files: Array.from({ length: 20 }, (_, index) => file(index)) }), TITLES, GOBLINS);
  assert.equal(view.files.length, MAX_FILES_SHOWN);
  assert.equal(view.moreFiles, 8);
  assert.deepEqual(view.files[0], { id: "src/file-0.rs", path: "src/file-0.rs", lines: "Line 1" });
  assert.equal(view.emptyNote, null);
});

test("no changes read as not checked before the engine looks, and as none after", () => {
  assert.equal(editsView(edits({ observed_at_ms: null }), TITLES, GOBLINS).emptyNote, "Not checked yet");
  assert.equal(editsView(edits(), TITLES, GOBLINS).emptyNote, "No changes yet");
  assert.equal(editsView(edits(), TITLES, GOBLINS).moreFiles, 0);
});

test("an incomplete record says so, with the engine's reason when it gave one", () => {
  assert.equal(editsView(edits(), TITLES, GOBLINS).incomplete, null);
  assert.deepEqual(editsView(edits({ is_incomplete: true }), TITLES, GOBLINS).incomplete, { reason: null });
  assert.deepEqual(editsView(edits({ is_incomplete: true, incomplete_reason: "git did not answer in time" }), TITLES, GOBLINS).incomplete, { reason: "git did not answer in time" });
  assert.equal(editsView(edits({ incomplete_reason: "stale" }), TITLES, GOBLINS).incomplete, null);
});

test("reported paths name the goblin that reported them when the web knows it, and count past six", () => {
  const reported = Array.from({ length: 9 }, (_, index) => ({ path: `docs/${index}.md`, chat_id: index === 0 ? "pip-chat" : "stranger-chat", reported_at_ms: 1 }));
  const view = editsView(edits({ reported }), TITLES, GOBLINS);
  assert.equal(view.reported.length, MAX_REPORTED_SHOWN);
  assert.equal(view.moreReported, 3);
  assert.deepEqual(view.reported.slice(0, 2), [
    { path: "docs/0.md", goblin: "Pip" },
    { path: "docs/1.md", goblin: null },
  ]);
});

test("overlaps keep the engine's order, with this quest first in each, so a decision never moves its overlap", () => {
  const view = editsView(edits({ overlaps: [overlap("owner", decided("remember-me", "owner")), overlap("ceo", decided("login-fix", "ceo")), overlap("open", null)] }), TITLES, GOBLINS);
  assert.deepEqual(
    view.overlaps.map((shown) => shown.id),
    ["owner", "ceo", "open"],
  );
  const [owner, ceo, open] = view.overlaps;
  assert.deepEqual(open, {
    id: "open",
    path: "src/open.rs",
    marginLines: 3,
    quests: [
      { quest: { taskId: "login-fix", title: "Login timeout fix" }, lines: "Whole file", isThisQuest: true, canContinue: true },
      { quest: { taskId: "remember-me", title: "Remember me" }, lines: "Lines 40-52", isThisQuest: false, canContinue: true },
    ],
    decision: null,
  });
  assert.deepEqual(
    ceo.quests.map((shown) => shown.canContinue),
    [false, true],
  );
  assert.deepEqual(ceo.decision, { continues: { taskId: "login-fix", title: "Login timeout fix" }, by: "ceo", reason: "ceo chose" });
  assert.deepEqual(
    owner.quests.map((shown) => shown.canContinue),
    [false, false],
  );
  assert.equal(owner.decision?.by, "owner");
});

test("past twelve overlaps the undecided are kept first, then the CEO's, and the rest are counted", () => {
  const decidedByOwner = Array.from({ length: 12 }, (_, index) => overlap(`owner-${index}`, decided("login-fix", "owner")));
  const view = editsView(edits({ overlaps: [...decidedByOwner, overlap("ceo", decided("login-fix", "ceo")), overlap("open", null)] }), TITLES, GOBLINS);
  assert.equal(view.overlaps.length, MAX_OVERLAPS_SHOWN);
  assert.equal(view.moreOverlaps, 2);
  assert.deepEqual(
    view.overlaps.slice(-2).map((shown) => shown.id),
    ["ceo", "open"],
  );
  assert.deepEqual(
    view.overlaps.slice(0, 10).map((shown) => shown.id),
    decidedByOwner.slice(0, 10).map((shown) => shown.id),
  );
});

test("an overlap with a quest the web does not know names it by its id", () => {
  const [shown] = editsView(edits({ overlaps: [overlap("open", null, "token-cleanup")] }), TITLES, GOBLINS).overlaps;
  assert.deepEqual(shown.quests[1].quest, { taskId: "token-cleanup", title: null });
});

test("a decided overlap takes the place of the one it decides and leaves the rest", () => {
  const before = edits({ overlaps: [overlap("open", null), overlap("other", null)] });
  const after = withDecidedOverlap(before, overlap("open", decided("login-fix", "owner")));
  assert.deepEqual(
    after.overlaps.map((shown) => shown.decision?.decided_by ?? null),
    ["owner", null],
  );
  assert.equal(before.overlaps[0].decision, null);
});
