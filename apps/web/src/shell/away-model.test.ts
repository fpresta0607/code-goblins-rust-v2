import test from "node:test";
import assert from "node:assert/strict";
import type { AwayReport, AwayStatus } from "../settings-api.ts";
import type { ComposerMode } from "../ui/composer-mode.ts";
import { awayMode, awayNotice, formatStretch, isSilencing, persistSeenReport, readSeenReport, reportView, SEEN_REPORT_KEY, shownReportId, switchPress, type AwayNotice, type ReportNames } from "./away-model.ts";

const status = (state: AwayStatus["switch"]["state"], lastReport: string | null = null): AwayStatus => ({ switch: { state }, last_report: lastReport });

const MODE_CASES: readonly (readonly [string, AwayStatus | null, string, ComposerMode])[] = [
  ["nothing read yet", null, "", "checking"],
  ["a read that failed before any answer", null, "The controller did not answer", "unknown"],
  ["off", status("off"), "", "ask"],
  ["on", status("on"), "", "away"],
  ["turning off", status("turning_off"), "", "saving"],
  ["unreadable", status("unreadable"), "", "unreadable"],
  ["on, with a later read failing", status("on"), "The controller did not answer", "away"],
];

for (const [name, read, error, expected] of MODE_CASES) {
  test(`awayMode shows ${name} as ${expected}`, () => {
    assert.equal(awayMode(read, error), expected);
  });
}

const NOTICE_CASES: readonly (readonly [ComposerMode, AwayNotice | null])[] = [
  ["checking", null],
  ["ask", null],
  ["away", null],
  ["saving", { text: "Away is saving its report", tone: "muted" }],
  ["unreadable", { text: "Away cannot be read, so nothing is decided or landed until you reset it", tone: "danger" }],
  ["unknown", null],
];

for (const [mode, notice] of NOTICE_CASES) {
  test(`the ${mode} mode ${notice ? "tells the owner in his own words" : "adds no line"}`, () => {
    assert.deepEqual(awayNotice(mode), notice);
    if (notice) assert.doesNotMatch(notice.text, /owner|his /);
  });
}

const PRESS_CASES: readonly (readonly [ComposerMode, "on" | "off" | null, boolean])[] = [
  ["checking", null, false],
  ["ask", "on", false],
  ["away", "off", true],
  ["saving", null, false],
  ["unreadable", "off", true],
  ["unknown", null, false],
];

for (const [mode, press, isSilenced] of PRESS_CASES) {
  test(`in the ${mode} mode the switch ${press === null ? "offers nothing" : `turns Away ${press}`} and the owner is ${isSilenced ? "" : "not "}silenced`, () => {
    assert.equal(switchPress(mode), press);
    assert.equal(isSilencing(mode), isSilenced);
  });
}

const REPORT_CASES: readonly (readonly [string, AwayStatus | null, string | null, string | null])[] = [
  ["nothing read", null, null, null],
  ["off with no report saved", status("off"), null, null],
  ["off with a report not seen", status("off", "away-2"), "away-1", "away-2"],
  ["off with the report already seen", status("off", "away-2"), "away-2", null],
  ["on again before the report was seen", status("on", "away-2"), null, null],
  ["saving the next report", status("turning_off", "away-2"), null, null],
  ["unreadable", status("unreadable", "away-2"), null, null],
];

for (const [name, read, seen, expected] of REPORT_CASES) {
  test(`the return report shown when ${name} is ${expected ?? "none"}`, () => {
    assert.equal(shownReportId(read, seen), expected);
  });
}

const STRETCH_CASES: readonly (readonly [number, string])[] = [
  [20_000, "under 1m"],
  [60_000, "1m"],
  [45 * 60_000, "45m"],
  [3 * 3_600_000, "3h"],
  [3 * 3_600_000 + 12 * 60_000, "3h 12m"],
  [26 * 3_600_000, "1d 2h"],
  [48 * 3_600_000, "2d"],
];

for (const [ms, expected] of STRETCH_CASES) {
  test(`a stretch of ${ms}ms reads ${expected}`, () => {
    assert.equal(formatStretch(ms), expected);
  });
}

test("the report seen last is kept under its own key", () => {
  const stored = new Map<string, string>();
  const storage = { getItem: (key: string) => stored.get(key) ?? null, setItem: (key: string, value: string) => void stored.set(key, value) };
  assert.equal(readSeenReport(storage), null);
  persistSeenReport("away-2", storage);
  assert.equal(readSeenReport(storage), "away-2");
  assert.deepEqual([...stored.keys()], [SEEN_REPORT_KEY]);
});

const decision = (seq: number, subject: "choice" | "goblin_question" | "proposal", decided: string, taskId: string | null, changedTo?: string | null) => ({
  seq,
  ...(changedTo === undefined ? {} : { changed_to: changedTo }),
  record: { outcome: "decided" as const, question: `Question ${seq}?`, options: ["v1", "v2", "approve", "decline"], decided, evidence: `Evidence ${seq}.`, subject: { kind: subject }, task_id: taskId },
});

const REPORT: AwayReport = {
  stretch: { id: "away-2", since_ms: 0 },
  ending: { ended_at_ms: 3 * 3_600_000 + 12 * 60_000 },
  is_reset: false,
  finished: [
    { task_id: "login-fix", title: "Login timeout fix", project_id: "atlas", state: "ready" },
    { task_id: "old-export", title: "Old export", project_id: "studio", state: "cancelled" },
  ],
  decided_for_owner: [decision(4, "choice", "v2", null), decision(6, "proposal", "approve", null, "Hold the plan until Monday")],
  decided_for_goblins: [decision(5, "goblin_question", "v1", "login-fix", null), decision(7, "goblin_question", "v1", "gone")],
  done_through_owner_api: [
    { kind: "answered_question", project_id: "atlas" },
    { kind: "resolved_proposal", decision: "declined" },
    { kind: "delivery", operation: "merge", project_id: "atlas" },
  ],
  needs_owner: [
    { kind: "question", project_id: "atlas", question_id: "q-3", prompt: "\nWhich release first?\n\nMore detail." },
    { kind: "proposal", proposal_id: "export", title: "Export speed" },
    { kind: "step", seq: 8, what: "Sign in to the registry", why: "sign_in" },
    { kind: "landing", task_id: "login-fix", title: "Login timeout fix", project_id: "atlas" },
    { kind: "permission", chat_id: "pip-chat", request_id: "r-1", title: "cargo test" },
    { kind: "connector_approval", project_id: "atlas", server_id: "github", operation_id: "o-1", tool: "create_issue" },
  ],
  under_way: [{ task_id: "docs", title: "Docs update", project_id: "unlisted", state: "needs_attention" }],
  notes: [],
};

const PIP = { persona: "builder", name: "Pip" };
const MOSS = { persona: "reviewer", name: "Moss" };
const CEO = { persona: "ceo", name: "CEO" };

const NAMES: ReportNames = {
  project: (id) => ({ atlas: "Atlas", studio: "Studio" })[id] ?? id,
  goblinForTask: (taskId) => (taskId === "login-fix" ? PIP : null),
  goblinForChat: (chatId) => (chatId === "moss-chat" ? MOSS : null),
};

test("the report keeps how long Away lasted", () => {
  assert.equal(reportView(REPORT, NAMES).duration, "3h 12m");
});

test("the report counts the shows Away held back, and says nothing of them when the engine does not", () => {
  assert.equal(reportView({ ...REPORT, shows_withheld: 4 }, NAMES).heldShows, 4);
  assert.equal(reportView(REPORT, NAMES).heldShows, null);
});

test("each decision wears the CEO's portrait, says what was chosen and for whom, and carries what was weighed", () => {
  const { decisions } = reportView(REPORT, NAMES);
  assert.deepEqual(
    decisions.map((line) => [line.seq, line.question, line.detail, line.goblin]),
    [
      [4, "Question 4?", "Chose v2, for you", CEO],
      [6, "Question 6?", "Approved, for you", CEO],
      [5, "Question 5?", "Chose v1, for Pip", CEO],
      [7, "Question 7?", "Chose v1, for a goblin", CEO],
    ],
  );
  assert.deepEqual(
    decisions.map((line) => [line.seq, line.changedTo]),
    [
      [4, null],
      [6, "Hold the plan until Monday"],
      [5, null],
      [7, null],
    ],
    "a decision the engine reports as changed carries what it was changed to",
  );
  assert.deepEqual(decisions[0].options, ["v1", "v2", "approve", "decline"]);
  assert.equal(decisions[0].evidence, "Evidence 4.");
});

test("what finished and what is under way name the goblin that did it, and what was done in the owner's name names nobody", () => {
  const view = reportView(REPORT, NAMES);
  assert.deepEqual(
    view.finished.map((line) => [line.icon, line.title, line.detail, line.goblin]),
    [
      ["check", "Login timeout fix", "Pip, Atlas, done", PIP],
      ["close", "Old export", "Studio, cancelled", null],
    ],
  );
  assert.deepEqual(
    view.underWay.map((line) => [line.title, line.detail, line.goblin]),
    [["Docs update", "unlisted, needs attention", null]],
  );
  assert.deepEqual(
    view.acts.map((line) => [line.title, line.detail, line.goblin]),
    [
      ["Answered a question", "Atlas, in your name", null],
      ["Declined a plan", "in your name", null],
      ["Merge started", "Atlas, in your name", null],
    ],
  );
});

test("everything still waiting for the owner names itself, why, and the goblin or CEO it concerns", () => {
  const view = reportView({ ...REPORT, needs_owner: [...REPORT.needs_owner, { kind: "permission", chat_id: "moss-chat", request_id: "r-2", title: "npm test" }] }, NAMES);
  assert.deepEqual(
    view.needsYou.map((line) => [line.icon, line.title, line.detail, line.goblin]),
    [
      ["question", "Which release first?", "Atlas, question", null],
      ["list", "Export speed", "CEO, plan to review", CEO],
      ["key", "Sign in to the registry", "CEO, needs your sign-in", CEO],
      ["merge", "Login timeout fix", "Pip, Atlas, waiting to land", PIP],
      ["shield", "cargo test", "permission to run", null],
      ["plug", "Create issue", "Github, call to approve", null],
      ["shield", "npm test", "Moss, permission to run", MOSS],
    ],
  );
});

test("a reset or a section the engine could not read is said plainly, and a quiet stretch has nothing waiting", () => {
  const quiet = reportView({ ...REPORT, needs_owner: [], is_reset: true, notes: ["finished work could not be read: disk full"] }, NAMES);
  assert.deepEqual(quiet.needsYou, []);
  assert.deepEqual(
    quiet.problems.map((fact) => [fact.icon, fact.text, fact.tone]),
    [
      ["warning", "Saved when Away was reset", "danger"],
      ["warning", "finished work could not be read: disk full", "danger"],
    ],
  );
  assert.deepEqual(reportView(REPORT, NAMES).problems, []);
});

