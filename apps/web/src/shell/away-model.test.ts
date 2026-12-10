import test from "node:test";
import assert from "node:assert/strict";
import type { AwayMerge, AwayReport, AwayStatus } from "../settings-api.ts";
import type { ComposerMode } from "../ui/composer-mode.ts";
import { awayMode, awayNotice, formatStretch, isSilencing, persistSeenReport, readSeenReport, reportView, SEEN_REPORT_KEY, shownReportId, switchPress, MESSAGE_LIMIT, type AwayNotice, type ReportNames } from "./away-model.ts";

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
    { task_id: "login-fix", title: "Login timeout fix", project_id: "atlas", state: "ready", merge: "merged", goblin: "Pip" },
    { task_id: "old-export", title: "Old export", project_id: "studio", state: "cancelled", merge: null, goblin: null },
  ],
  decided_for_owner: [decision(4, "choice", "v2", null), decision(6, "proposal", "approve", null, "Hold the plan until Monday")],
  decided_for_goblins: [decision(5, "goblin_question", "v1", "login-fix", null), decision(7, "goblin_question", "v1", "gone")],
  done_through_owner_api: [
    { at_ms: 1, kind: "answered_question", project_id: "atlas" },
    { at_ms: 2, kind: "resolved_proposal", decision: "declined" },
    { at_ms: 3, kind: "delivery", operation: "merge", project_id: "atlas" },
  ],
  needs_owner: [
    { kind: "question", project_id: "atlas", question_id: "q-3", prompt: "\nWhich release first?\n\nMore detail." },
    { kind: "proposal", proposal_id: "export", title: "Export speed" },
    { kind: "step", seq: 8, what: "Sign in to the registry", why: "sign_in" },
    { kind: "landing", task_id: "login-fix", title: "Login timeout fix", project_id: "atlas" },
    { kind: "permission", chat_id: "pip-chat", request_id: "r-1", title: "cargo test" },
    { kind: "connector_approval", project_id: "atlas", server_id: "github", operation_id: "o-1", tool: "create_issue" },
  ],
  under_way: [{ task_id: "docs", title: "Docs update", project_id: "unlisted", state: "needs_attention", merge: null, goblin: null }],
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
      ["merge", "Login timeout fix", "Pip, Atlas, merged", PIP],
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

test("a reset is said as a problem and each note the engine adds is one calm line, and a quiet stretch has nothing waiting", () => {
  const notes = ["finished work could not be read: disk full", "1 more of what was done through the owner's API in this stretch is not listed, past the first 500"];
  const quiet = reportView({ ...REPORT, needs_owner: [], is_reset: true, notes }, NAMES);
  assert.deepEqual(quiet.needsYou, []);
  assert.deepEqual(
    quiet.problems.map((fact) => [fact.icon, fact.text, fact.tone]),
    [
      ["warning", "Saved when Away was reset", "danger"],
      ["alert", notes[0], undefined],
      ["alert", notes[1], undefined],
    ],
  );
  assert.deepEqual(reportView(REPORT, NAMES).problems, []);
});

const MERGE_CASES: readonly (readonly [AwayMerge | null, string, string])[] = [
  ["merged", "merge", "Pip, Atlas, merged"],
  ["pending", "merge", "Pip, Atlas, merge started, not merged yet"],
  ["requested", "merge", "Pip, Atlas, merge started, not merged yet"],
  ["uncertain", "warning", "Pip, Atlas, merge could not be confirmed"],
  ["head_changed", "warning", "Pip, Atlas, the branch changed after it was checked"],
  [null, "check", "Pip, Atlas, done"],
];

for (const [merge, icon, detail] of MERGE_CASES) {
  test(`a finished quest whose merge is ${merge ?? "not reported"} says so in the owner's words`, () => {
    const [line] = reportView({ ...REPORT, finished: [{ ...REPORT.finished[0], merge }] }, NAMES).finished;
    assert.deepEqual([line.icon, line.detail], [icon, detail]);
  });
}

test("a goblin is shown only where the engine names one, with the portrait of its quest's role", () => {
  const view = reportView(
    {
      ...REPORT,
      finished: [{ ...REPORT.finished[0], goblin: "Rollo" }, { ...REPORT.finished[0], task_id: "unknown-quest", goblin: "Wren" }, { ...REPORT.finished[0], goblin: null }],
      under_way: [{ ...REPORT.under_way[0], task_id: "login-fix", goblin: "Pip" }],
    },
    NAMES,
  );
  assert.deepEqual(
    view.finished.map((line) => line.goblin),
    [{ persona: "builder", name: "Rollo" }, { persona: "general", name: "Wren" }, null],
  );
  assert.deepEqual(view.underWay.map((line) => [line.detail, line.goblin]), [["Pip, unlisted, needs attention", PIP]]);
});

test("every act done in the owner's name reads in plain words with the goblin it concerns, and an unknown one is one honest line", () => {
  const long = "Ship it once the checks pass. ".repeat(20);
  const view = reportView(
    {
      ...REPORT,
      done_through_owner_api: [
        { at_ms: 1, kind: "answered_permission", chat_id: "moss-chat", option_index: 0 },
        { at_ms: 2, kind: "answered_permission", chat_id: "gone-chat", option_index: null },
        { at_ms: 3, kind: "decided_connector_call", project_id: "atlas", server_id: "github", approved: true },
        { at_ms: 4, kind: "decided_connector_call", project_id: "atlas", server_id: "github", approved: false },
        { at_ms: 5, kind: "message_to_ceo", chat_id: "ceo-chat", text: "yes" },
        { at_ms: 6, kind: "message_to_ceo", chat_id: "ceo-chat", text: long },
        { at_ms: 7, kind: "message_to_ceo", chat_id: "ceo-chat", text: "**Merge**\n<b>now</b>" },
        { at_ms: 8, kind: "changed_schedule", schedule_id: "nightly-audit", title: "Nightly audit", change: "created" },
        { at_ms: 9, kind: "changed_schedule", schedule_id: "nightly-audit", title: "Nightly audit", change: "paused" },
        { kind: "unknown" },
      ],
    },
    { ...NAMES, goblinForChat: (chatId) => (chatId === "moss-chat" ? MOSS : chatId === "ceo-chat" ? CEO : null) },
  );
  assert.deepEqual(
    view.acts.map((line) => [line.icon, line.title, line.detail, line.goblin]),
    [
      ["shield", "Answered a permission request", "Moss, in your name", MOSS],
      ["shield", "Answered a permission request", "in your name", null],
      ["plug", "Approved a connector call", "Github, Atlas, in your name", null],
      ["plug", "Declined a connector call", "Github, Atlas, in your name", null],
      ["comment", "Message to the CEO", "yes", CEO],
      ["comment", "Message to the CEO", view.acts[5].detail, CEO],
      ["comment", "Message to the CEO", "**Merge** <b>now</b>", CEO],
      ["clock", "Schedule created", "Nightly audit, in your name", null],
      ["clock", "Schedule paused", "Nightly audit, in your name", null],
      ["question", "An action this screen does not know", "in your name", null],
    ],
  );
  assert.ok(view.acts[5].detail.length <= MESSAGE_LIMIT + 1 && view.acts[5].detail.endsWith("\u2026"), "a long message is bounded");});

test("a plan revised in the owner's name reads like the plans approved and declined", () => {
  const view = reportView({ ...REPORT, done_through_owner_api: [{ at_ms: 1, kind: "revised_proposal" }] }, NAMES);

  assert.deepEqual(
    view.acts.map((line) => [line.icon, line.title, line.detail, line.goblin]),
    [["list", "Asked for changes to a plan", "in your name", null]],
  );
});

const UNSEEN_TITLES: readonly (readonly [string, string])[] = [
  ["an empty title", ""],
  ["a title of zero-width spaces", "\u200b\u200b"],
  ["a title of spaces, a word joiner and a Hangul filler", " \u2060\u3164 "],
];

for (const [name, title] of UNSEEN_TITLES) {
  test(`a landing and a merge train entry with ${name} are named by their quest id in the report`, () => {
    const report: AwayReport = {
      ...REPORT,
      needs_owner: [
        { kind: "landing", task_id: "login-fix", title, project_id: "atlas" },
        { kind: "merge_train", entry_id: "land-login", task_id: "login-fix", project_id: "atlas", title, state: "uncertain", reason: null },
      ],
    };
    assert.deepEqual(
      reportView(report, NAMES).needsYou.map((line) => line.title),
      ["login-fix", "login-fix"],
    );
  });
}

