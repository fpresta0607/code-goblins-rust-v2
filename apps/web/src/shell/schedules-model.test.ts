import assert from "node:assert/strict";
import test from "node:test";
import type { Schedule, ScheduleRun, Timing } from "../schedules-api.ts";
import { draftOf, localEntry, readDraft, readLocalEntry, repeatChoices, scheduleIdFor, scheduleRows, type ScheduleDraft } from "./schedules-model.ts";

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;
const NOW = Date.UTC(2027, 0, 15, 7, 30);
const DUE = Date.UTC(2027, 0, 15, 8, 0);
const ZONE = "UTC";
const DAILY: Timing = { kind: "every", first_at_ms: DUE - DAY, interval_seconds: 86_400 };

const run = (change: Partial<ScheduleRun> = {}): ScheduleRun => ({ due_at_ms: DUE - DAY, state: "handed", missed_due_at_ms: [], missed_count: 0, started_at_ms: DUE - DAY + 5_000, settled_at_ms: DUE - DAY + 9_000, ...change });
const schedule = (change: Partial<Schedule> = {}): Schedule => ({
  id: "nightly-audit",
  project_id: "atlas",
  title: "Nightly audit",
  ask: "Audit the open pull requests.",
  timing: DAILY,
  revision: 3,
  is_paused: false,
  next_due_at_ms: DUE,
  last_run: run(),
  created_at_ms: DUE - 2 * DAY,
  updated_at_ms: DUE - DAY,
  ...change,
});
const projectName = (id: string) => (id === "atlas" ? "Atlas" : id);
const rowOf = (change: Partial<Schedule>) => scheduleRows([schedule(change)], projectName, ZONE)[0];
const factsOf = (change: Partial<Schedule>) => rowOf(change).facts.map((fact) => [fact.icon, fact.text, fact.tone ?? null]);

test("a row names the schedule, its project and how often it repeats, with its next due time and last result", () => {
  assert.deepEqual(rowOf({}), {
    id: "nightly-audit",
    title: "Nightly audit",
    detail: "Atlas, every day",
    isPaused: false,
    facts: [
      { icon: "clock", text: "Next due Jan 15, 2027, 8:00 AM" },
      { icon: "check", text: "Handed to the CEO, due Jan 14, 2027, 8:00 AM" },
    ],
  });
});

test("rows keep the order the engine listed them in", () => {
  const rows = scheduleRows([schedule({ id: "b", title: "Second saved" }), schedule({ id: "a", title: "First by name" })], projectName, ZONE);
  assert.deepEqual(rows.map((row) => row.id), ["b", "a"]);
});

const REPEAT_WORDS: readonly (readonly [Timing, string])[] = [
  [{ kind: "once", at_ms: DUE }, "Atlas, once"],
  [{ kind: "every", first_at_ms: DUE, interval_seconds: 3_600 }, "Atlas, every hour"],
  [{ kind: "every", first_at_ms: DUE, interval_seconds: 604_800 }, "Atlas, every week"],
  [{ kind: "every", first_at_ms: DUE, interval_seconds: 60 }, "Atlas, every minute"],
  [{ kind: "every", first_at_ms: DUE, interval_seconds: 5_400 }, "Atlas, every 90 minutes"],
  [{ kind: "every", first_at_ms: DUE, interval_seconds: 7_200 }, "Atlas, every 2 hours"],
  [{ kind: "every", first_at_ms: DUE, interval_seconds: 259_200 }, "Atlas, every 3 days"],
  [{ kind: "every", first_at_ms: DUE, interval_seconds: 1_209_600 }, "Atlas, every 2 weeks"],
  [{ kind: "every", first_at_ms: DUE, interval_seconds: 90 }, "Atlas, every 90 seconds"],
];

for (const [timing, detail] of REPEAT_WORDS) {
  test(`a schedule that repeats every ${timing.kind === "once" ? "never" : timing.interval_seconds} seconds reads ${detail}`, () => {
    assert.equal(rowOf({ timing }).detail, detail);
  });
}

test("a paused schedule says so in place of a due time, and a one-time ask that ran is not due again", () => {
  assert.deepEqual(factsOf({ is_paused: true })[0], ["pause", "Paused", null]);
  assert.equal(rowOf({ is_paused: true }).isPaused, true);
  assert.deepEqual(factsOf({ timing: { kind: "once", at_ms: DUE - DAY }, next_due_at_ms: null })[0], ["clock", "Not due again", null]);
});

const RESULTS: readonly (readonly [ScheduleRun["state"], readonly [string, string, string | null]])[] = [
  ["waiting", ["inbox", "Waiting for the CEO, due Jan 14, 2027, 8:00 AM", null]],
  ["in_progress", ["play", "With the CEO now, due Jan 14, 2027, 8:00 AM", null]],
  ["handed", ["check", "Handed to the CEO, due Jan 14, 2027, 8:00 AM", null]],
  ["failed", ["warning", "Hand-over failed, due Jan 14, 2027, 8:00 AM", "danger"]],
  ["cancelled", ["close", "Cancelled before the CEO took it, due Jan 14, 2027, 8:00 AM", null]],
  ["uncertain", ["question", "Uncertain and not repeated, due Jan 14, 2027, 8:00 AM", "waiting"]],
  ["withdrawn", ["minus", "Withdrawn before it reached the CEO, due Jan 14, 2027, 8:00 AM", null]],
];

for (const [state, fact] of RESULTS) {
  test(`a last run that is ${state} reads in plain words with the due time it ran for`, () => {
    assert.deepEqual(factsOf({ last_run: run({ state }) })[1], fact);
  });
}

test("a schedule that never ran says so", () => {
  assert.deepEqual(factsOf({ last_run: null })[1], ["minus", "Never run", null]);
});

test("a run that stood in for missed due times says how many and which", () => {
  const missed = [DUE - DAY - 3 * HOUR, DUE - DAY - 2 * HOUR, DUE - DAY - HOUR];
  assert.deepEqual(factsOf({ last_run: run({ missed_due_at_ms: missed, missed_count: 3 }) })[2], ["warning", "One run for 3 missed due times, Jan 14, 2027, 5:00 AM to Jan 14, 2027, 7:00 AM", "waiting"]);
  assert.deepEqual(factsOf({ last_run: run({ missed_due_at_ms: [missed[2]], missed_count: 1 }) })[2], ["warning", "One run for 1 missed due time, Jan 14, 2027, 7:00 AM", "waiting"]);
  assert.deepEqual(factsOf({ last_run: run({ missed_due_at_ms: missed, missed_count: 1_000 }) })[2], ["warning", "One run for 1,000 missed due times, the last Jan 14, 2027, 7:00 AM", "waiting"]);
  assert.equal(factsOf({}).length, 2, "a run that missed nothing has no third line");
});

test("the repeat choices are once and three plain rhythms, plus the saved rhythm when it is none of them", () => {
  const presets = [
    { id: "once", name: "Once" },
    { id: "3600", name: "Every hour" },
    { id: "86400", name: "Every day" },
    { id: "604800", name: "Every week" },
  ];
  assert.deepEqual(repeatChoices(null), presets);
  assert.deepEqual(repeatChoices(DAILY), presets);
  assert.deepEqual(repeatChoices({ kind: "once", at_ms: DUE }), presets);
  assert.deepEqual(repeatChoices({ kind: "every", first_at_ms: DUE, interval_seconds: 5_400 }), [...presets, { id: "5400", name: "Every 90 minutes" }]);
});

test("a time entry reads back as the minute it names, and anything else is no time", () => {
  assert.equal(readLocalEntry(localEntry(DUE)), DUE);
  assert.match(localEntry(DUE), /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}$/);
  assert.equal(localEntry(DUE + 59_000), localEntry(DUE), "seconds are not shown");
  for (const text of ["", "tomorrow", "2027-01-15", "2027-13-40T08:00", "2027-01-15T08:00:00Z"]) assert.equal(readLocalEntry(text), null, text);
});

test("a new draft starts on the first project, once, at the next full hour on the owner's clock", () => {
  const started = draftOf(null, ["atlas", "studio"], NOW);
  assert.deepEqual({ ...started, when: "" }, { projectId: "atlas", title: "", ask: "", when: "", repeatId: "once" });
  assert.equal(draftOf(null, [], NOW).projectId, "");
  for (const now of [NOW, DUE, DUE + 59 * MINUTE + 59_000]) {
    const at = readLocalEntry(draftOf(null, ["atlas"], now).when);
    assert.ok(at !== null && at > now && at <= now + HOUR, "the time is ahead by an hour at most");
    assert.equal(new Date(at).getMinutes(), 0);
  }
});

test("a draft of a saved schedule carries what was saved", () => {
  assert.deepEqual(draftOf(schedule(), ["atlas"], NOW), { projectId: "atlas", title: "Nightly audit", ask: "Audit the open pull requests.", when: localEntry(DUE - DAY), repeatId: "86400" });
  assert.equal(draftOf(schedule({ timing: { kind: "once", at_ms: DUE } }), ["atlas"], NOW).repeatId, "once");
});

const draft = (change: Partial<ScheduleDraft> = {}): ScheduleDraft => ({ projectId: "atlas", title: " Release notes ", ask: " Draft the release notes. ", when: localEntry(DUE), repeatId: "once", ...change });

test("a draft becomes the entry the engine takes, with its words trimmed", () => {
  assert.deepEqual(readDraft(draft(), null, NOW), { kind: "entry", entry: { project_id: "atlas", title: "Release notes", ask: "Draft the release notes.", timing: { kind: "once", at_ms: DUE } } });
  assert.deepEqual(readDraft(draft({ repeatId: "604800" }), null, NOW), {
    kind: "entry",
    entry: { project_id: "atlas", title: "Release notes", ask: "Draft the release notes.", timing: { kind: "every", first_at_ms: DUE, interval_seconds: 604_800 } },
  });
});

const REFUSED_DRAFTS: readonly (readonly [string, Partial<ScheduleDraft>, string])[] = [
  ["no project", { projectId: "" }, "Pick a project"],
  ["a blank title", { title: "  " }, "Enter a title"],
  ["a title past 120 bytes", { title: "é".repeat(61) }, "That title is too long"],
  ["a blank ask", { ask: "\n " }, "Enter the ask"],
  ["an ask past 8 KB", { ask: "a".repeat(8 * 1024 + 1) }, "That ask is too long"],
  ["no time", { when: "" }, "Pick a time"],
  ["a time that has passed", { when: localEntry(NOW - HOUR) }, "Pick a time ahead"],
  ["a time that is now", { when: localEntry(NOW) }, "Pick a time ahead"],
  ["a rhythm that is no number", { repeatId: "weekly" }, "Pick how it repeats"],
];

for (const [name, change, problem] of REFUSED_DRAFTS) {
  test(`a draft with ${name} is refused before it is sent`, () => {
    assert.deepEqual(readDraft(draft(change), null, NOW), { kind: "refused", problem });
  });
}

test("an edit that leaves the time alone keeps the saved timing to the millisecond, even once it has passed", () => {
  const saved = schedule({ timing: { kind: "every", first_at_ms: DUE - DAY + 42_500, interval_seconds: 86_400 } });
  const kept = readDraft({ ...draftOf(saved, ["atlas"], NOW), title: "Morning audit" }, saved, NOW);
  assert.deepEqual(kept, { kind: "entry", entry: { project_id: "atlas", title: "Morning audit", ask: "Audit the open pull requests.", timing: saved.timing } });
});

test("an edit that changes the time or the rhythm needs a time ahead", () => {
  const saved = schedule();
  const savedDraft = draftOf(saved, ["atlas"], NOW);
  assert.deepEqual(readDraft({ ...savedDraft, repeatId: "3600" }, saved, NOW), { kind: "refused", problem: "Pick a time ahead" });
  assert.deepEqual(readDraft({ ...savedDraft, when: localEntry(DUE + HOUR), repeatId: "3600" }, saved, NOW), {
    kind: "entry",
    entry: { project_id: "atlas", title: "Nightly audit", ask: "Audit the open pull requests.", timing: { kind: "every", first_at_ms: DUE + HOUR, interval_seconds: 3_600 } },
  });
});

test("a new schedule's id reads like its title and ends with the mark of the save that made it", () => {
  const save = "3f9a2b1c-aaaa-4bbb-8ccc-0123456789ab";
  assert.equal(scheduleIdFor("Nightly audit", save), "nightly-audit-3f9a2b1c");
  assert.equal(scheduleIdFor("  Release: v2 / notes!  ", save), "release-v2-notes-3f9a2b1c");
  assert.equal(scheduleIdFor("\u65e5\u672c\u8a9e", save), "schedule-3f9a2b1c");
  assert.equal(scheduleIdFor("a".repeat(120), save), `${"a".repeat(40)}-3f9a2b1c`);
  assert.notEqual(scheduleIdFor("Nightly audit", "77777777-aaaa-4bbb-8ccc-0123456789ab"), scheduleIdFor("Nightly audit", save));
});
