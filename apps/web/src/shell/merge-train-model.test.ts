import assert from "node:assert/strict";
import test from "node:test";
import PINNED from "../gallery/merge-train.json" with { type: "json" };
import { ENTRY_STATES, readTrain, type EntryState, type Hold, type Train, type TrainEntry } from "../merge-train-api.ts";
import {
  canRemove,
  entryDetail,
  entryTitle,
  isPossiblyMerged,
  landingCardView,
  landingNeeds,
  nextTrainBook,
  NO_TRAIN_BOOK,
  ownerNeed,
  PLAIN_REMOVAL,
  reasonView,
  shownText,
  stateWords,
  trainGroups,
  trainOrder,
  withRemoval,
  type ProjectTrain,
  type TrainBook,
  type TrainRead,
} from "./merge-train-model.ts";

const NOW = Date.UTC(2026, 11, 9, 12, 0);
const POSSIBLE_MERGE = "the owner removed it while a push or a merge of its pull request may have happened; inspect the pull request before landing the task again";
const PINNED_TRAIN = readTrain(PINNED, "atlas");

const entry = (id: string, position: number, state: EntryState, parts: Partial<TrainEntry> = {}): TrainEntry => ({
  id,
  position,
  task_id: id,
  title: `Quest ${id}`,
  state,
  lander: "ceo",
  head: null,
  reason: null,
  note: null,
  deadline_ms: null,
  pull_request_url: null,
  checks: "pending",
  ...parts,
});
const train = (projectId: string, entries: readonly TrainEntry[], openNotListed = 0, hold: Hold | null = null): Train => ({ project_id: projectId, hold, entries: [...entries], open_not_listed: openNotListed });
const quest = (id: string, state: string, cleanup: "retained" | "pending" | "removed" = "retained") => ({ id, state, cleanup });
const fresh = (shown: Train): ProjectTrain => ({ projectId: shown.project_id, train: shown, readFailure: null });
const stale = (shown: Train, readFailure: string): ProjectTrain => ({ projectId: shown.project_id, train: shown, readFailure });

const WORDS: readonly (readonly [EntryState, string])[] = [
  ["queued", "Queued"],
  ["committing", "Committing"],
  ["updating", "Updating"],
  ["verifying", "Verifying"],
  ["shipping", "Pushing"],
  ["merging", "Merging"],
  ["requested", "In merge queue"],
  ["uncertain", "Uncertain"],
  ["awaiting_owner", "Waiting for you"],
  ["landed", "Landed"],
  ["failed", "Failed"],
  ["removed", "Removed"],
];

for (const [state, words] of WORDS) {
  test(`an entry that is ${state} reads as ${words}`, () => {
    const reason = state === "removed" ? PLAIN_REMOVAL : null;
    assert.equal(stateWords({ state, reason }), words);
  });
}

test("every state the engine writes has its words", () => {
  assert.deepEqual(
    WORDS.map(([state]) => state),
    [...ENTRY_STATES],
  );
});

const POSSIBLY_MERGED: readonly (readonly [string, Pick<TrainEntry, "state" | "reason">, boolean])[] = [
  ["a removal in the engine's possible merge sentence", { state: "removed", reason: POSSIBLE_MERGE }, true],
  ["a plain removal", { state: "removed", reason: PLAIN_REMOVAL }, false],
  ["a removal with a reason this screen does not know", { state: "removed", reason: "removed while the host was down" }, true],
  ["a removal with no reason", { state: "removed", reason: null }, true],
  ["a failure", { state: "failed", reason: POSSIBLE_MERGE }, false],
  ["an uncertain entry", { state: "uncertain", reason: "its merge step did not finish by its deadline" }, false],
];

const FLAGGED: readonly (readonly [string, Pick<TrainEntry, "state" | "reason"> & { has_possible_merge: boolean }, boolean])[] = [
  ["a removal the engine flags as a possible merge, whatever its reason", { state: "removed", reason: PLAIN_REMOVAL, has_possible_merge: true }, true],
  ["a removal the engine flags as plain, whatever its reason", { state: "removed", reason: "removed while the host was down", has_possible_merge: false }, false],
  ["a removal flagged and in the engine's possible merge sentence", { state: "removed", reason: POSSIBLE_MERGE, has_possible_merge: true }, true],
];

for (const [name, value, expected] of FLAGGED) {
  test(`${name} ${expected ? "may" : "did not"} have merged`, () => {
    assert.equal(isPossiblyMerged(value), expected);
  });
}

test("a removal reply flagged as a possible merge makes its entry read so, even with the plain sentence", () => {
  const removal = { id: "land-search", state: "removed" as const, reason: PLAIN_REMOVAL, note: null, deadline_ms: null, has_possible_merge: true };
  const removed = withRemoval(PINNED_TRAIN, removal).entries.find((listed) => listed.id === "land-search");
  assert.ok(removed);
  assert.equal(stateWords(removed), "Removed, may have merged");
  assert.deepEqual(reasonView(removed), { text: PLAIN_REMOVAL, isPossibleMerge: true });
  assert.equal(ownerNeed(removed, [removed], []), "possible_merge");
});

for (const [name, value, expected] of POSSIBLY_MERGED) {
  test(`${name} ${expected ? "may" : "did not"} have merged`, () => {
    assert.equal(isPossiblyMerged(value), expected);
  });
}

test("a removal that may have merged says so in its words", () => {
  assert.equal(stateWords({ state: "removed", reason: POSSIBLE_MERGE }), "Removed, may have merged");
});

const REMOVABLE: readonly (readonly [EntryState, boolean])[] = [
  ["queued", true],
  ["committing", false],
  ["updating", false],
  ["verifying", true],
  ["shipping", false],
  ["merging", false],
  ["requested", true],
  ["uncertain", true],
  ["awaiting_owner", true],
  ["landed", false],
  ["failed", false],
  ["removed", false],
];

for (const [state, expected] of REMOVABLE) {
  test(`an entry that is ${state} ${expected ? "offers" : "does not offer"} removal`, () => {
    assert.equal(canRemove({ state }), expected);
  });
}

const TEXTS: readonly (readonly [string, string | null, string | null])[] = [
  ["no text", null, null],
  ["empty text", "", null],
  ["spaces", "   ", null],
  ["words", "the host did not answer", "the host did not answer"],
  ["zero-width spaces", "\u200b\u200c\u200d", null],
  ["word joiners and an Arabic letter mark", " \u2060\u061c ", null],
  ["a Hangul filler", "\u3164", null],
  ["a blank Braille pattern", "\u2800", null],
  ["variation selectors", "\ufe00\ufe0f", null],
  ["deprecated format characters", "\u206a\u206f", null],
  ["musical format characters", "\u{1d173}\u{1d17a}", null],
  ["tag characters", "\u{e0000}\u{e0041}\u{e007f}", null],
  ["supplementary variation selectors", "\u{e0100}\u{e01ef}", null],
  ["a word with a variation selector", "ok\ufe0f", "ok\ufe0f"],
  ["words joined by a zero-width space", "host\u200bdown", "host\u200bdown"],
];

const TITLES: readonly (readonly [string, string, string])[] = [
  ["a title of words", "Search ranking", "Search ranking"],
  ["a title of zero-width spaces", "\u200b\u200b", "search"],
  ["a title of spaces, a word joiner and a Hangul filler", " \u2060\u3164 ", "search"],
  ["a title of a blank Braille pattern and tag characters", "\u2800\u{e0041}\u{e0042}", "search"],
  ["a title of variation selectors and musical format characters", "\ufe0f\u{e0100}\u{1d173}\u206a", "search"],
  ["a title with a zero-width space between words", "F\u200bixes search", "F\u200bixes search"],
];

for (const [name, title, shown] of TITLES) {
  test(`${name} is drawn as ${JSON.stringify(shown)}`, () => {
    assert.equal(entryTitle({ title, task_id: "search" }), shown);
  });
}

test("an entry whose title has no visible character is named by its quest id on its row and its card", () => {
  const blank = entry("search", 1, "uncertain", { title: "\u200b\u3164", reason: "\u200b", note: "\u2060" });
  const [group] = trainGroups([fresh(train("atlas", [blank]))], [], (id) => id, NOW);
  assert.ok(group.content.kind === "rows");
  const [row] = group.content.open;
  assert.deepEqual(row.quest, { taskId: "search", title: "search" });
  assert.equal(row.reason, null);
  assert.equal(row.note, null);
  const [need] = landingNeeds([fresh(train("atlas", [blank]))], []);
  const card = landingCardView(need, "general", "Atlas", NOW);
  assert.equal(card.title, "search");
  assert.equal(card.reason, null);
});

for (const [name, value, shown] of TEXTS) {
  test(`${name} is ${shown === null ? "not shown" : "shown as it is"}`, () => {
    assert.equal(shownText(value), shown);
  });
}

const NEEDS: readonly (readonly [string, TrainEntry, readonly TrainEntry[], ReturnType<typeof quest>[], ReturnType<typeof ownerNeed>])[] = [
  ["an uncertain entry", entry("a", 1, "uncertain"), [], [], "uncertain"],
  ["a parked entry", entry("a", 1, "awaiting_owner"), [], [], "awaiting_owner"],
  ["a failure that is its quest's latest landing", entry("a", 1, "failed"), [], [quest("a", "ready")], "failed"],
  ["a failure of a quest this screen has not read", entry("a", 1, "failed"), [], [], "failed"],
  ["a failure the quest has landed again since", entry("a", 1, "failed"), [entry("a-again", 2, "landed", { task_id: "a" })], [], null],
  ["a failure of a cancelled quest", entry("a", 1, "failed"), [], [quest("a", "cancelled")], null],
  ["a failure of a quest whose worktree was removed", entry("a", 1, "failed"), [], [quest("a", "ready", "removed")], null],
  ["a possible merge", entry("a", 1, "removed", { reason: POSSIBLE_MERGE }), [], [], "possible_merge"],
  ["a possible merge the quest has landed again since", entry("a", 1, "removed", { reason: POSSIBLE_MERGE }), [entry("a-again", 2, "queued", { task_id: "a" })], [], null],
  ["a plain removal", entry("a", 1, "removed", { reason: PLAIN_REMOVAL }), [], [], null],
  ...(["queued", "committing", "updating", "verifying", "shipping", "merging", "requested", "landed"] as const).map(
    (state): readonly [string, TrainEntry, readonly TrainEntry[], ReturnType<typeof quest>[], ReturnType<typeof ownerNeed>] => [`an entry that is ${state}`, entry("a", 1, state), [], [], null],
  ),
];

for (const [name, subject, others, quests, expected] of NEEDS) {
  test(`${name} ${expected === null ? "does not need" : "needs"} the owner`, () => {
    assert.equal(ownerNeed(subject, [subject, ...others], quests), expected);
  });
}

test("the pinned train needs the owner for its uncertain, parked and failed entries", () => {
  assert.deepEqual(
    landingNeeds([fresh(PINNED_TRAIN)], []).map((need) => [need.entry.id, need.need]),
    [
      ["land-sign-in", "awaiting_owner"],
      ["land-search", "uncertain"],
      ["land-export", "failed"],
    ],
  );
});

test("what needs the owner comes in the engine's order: open and possible merges by project, then failures newest first", () => {
  const atlas = train("atlas", [
    entry("old-fail", 1, "failed"),
    entry("maybe", 2, "removed", { reason: POSSIBLE_MERGE }),
    entry("new-fail", 3, "failed"),
    entry("parked", 4, "awaiting_owner"),
  ]);
  const studio = train("studio", [entry("stuck", 1, "uncertain"), entry("studio-fail", 2, "failed")]);
  assert.deepEqual(
    landingNeeds([fresh(studio), fresh(atlas)], []).map((need) => `${need.projectId}:${need.entry.id}`),
    ["atlas:maybe", "atlas:parked", "studio:stuck", "atlas:new-fail", "studio:studio-fail", "atlas:old-fail"],
  );
});

test("a train whose latest read failed keeps its landings in front of the owner, marked with the read's error", () => {
  const needs = landingNeeds([stale(PINNED_TRAIN, "The controller did not answer"), { projectId: "studio", train: null, readFailure: "The controller did not answer" }], []);
  assert.deepEqual(
    needs.map((need) => [need.entry.id, need.readFailure]),
    [
      ["land-sign-in", "The controller did not answer"],
      ["land-search", "The controller did not answer"],
      ["land-export", "The controller did not answer"],
    ],
  );
  const card = landingCardView(needs[0], "general", "Atlas", NOW);
  assert.equal(card.outOfDate, "Possibly out of date: The controller did not answer");
  assert.equal(card.canRemove, false, "nothing is removed on an entry that may have moved on");
});

test("a fresh read's landings carry no read error and keep their removal", () => {
  const [parked] = landingNeeds([fresh(PINNED_TRAIN)], []);
  assert.equal(parked.readFailure, null);
  const card = landingCardView(parked, "general", "Atlas", NOW);
  assert.equal(card.outOfDate, null);
  assert.equal(card.canRemove, true);
});

test("the train reads open entries head first, then ended ones newest first", () => {
  const entries = [
    entry("landed", 1, "landed"),
    entry("removed", 2, "removed", { reason: PLAIN_REMOVAL }),
    entry("verifying", 3, "verifying"),
    entry("failed", 4, "failed"),
    entry("parked", 5, "awaiting_owner"),
    entry("queued", 6, "queued"),
  ];
  const { open, ended } = trainOrder(entries);
  assert.deepEqual(
    open.map((listed) => listed.id),
    ["verifying", "parked", "queued"],
  );
  assert.deepEqual(
    ended.map((listed) => listed.id),
    ["failed", "removed", "landed"],
  );
});

test("the pinned train reads in that order", () => {
  const { open, ended } = trainOrder(PINNED_TRAIN.entries);
  assert.deepEqual(
    [...open, ...ended].map((listed) => listed.id),
    ["land-sign-in", "land-search", "land-docs", "land-export", "land-login"],
  );
});

const REASONS: readonly (readonly [string, Pick<TrainEntry, "state" | "reason">, ReturnType<typeof reasonView>])[] = [
  ["a possible merge", { state: "removed", reason: POSSIBLE_MERGE }, { text: POSSIBLE_MERGE, isPossibleMerge: true }],
  ["a failure", { state: "failed", reason: "the remote rejected the push" }, { text: "the remote rejected the push", isPossibleMerge: false }],
  ["a failure with an empty reason", { state: "failed", reason: "" }, null],
  ["a parked entry", { state: "awaiting_owner", reason: "task sign-in is Critical" }, { text: "task sign-in is Critical", isPossibleMerge: false }],
  ["a plain removal", { state: "removed", reason: PLAIN_REMOVAL }, { text: PLAIN_REMOVAL, isPossibleMerge: false }],
  ["a queued entry", { state: "queued", reason: null }, null],
];

for (const [name, value, expected] of REASONS) {
  test(`${name} shows ${expected === null ? "no reason" : expected.isPossibleMerge ? "its reason set apart" : "its reason as it is"}`, () => {
    assert.deepEqual(reasonView(value), expected);
  });
}

const DETAILS: readonly (readonly [string, TrainEntry, string])[] = [
  ["a queued entry", entry("a", 7, "queued"), "Queued, position 7"],
  ["a verifying entry with its deadline", entry("a", 1, "verifying", { deadline_ms: NOW + 3 * 60 * 60_000 }), "Verifying, deadline 3:00 PM, position 1"],
  ["an updating entry with its deadline", entry("a", 2, "updating", { deadline_ms: NOW + 45 * 60_000 }), "Updating, deadline 12:45 PM, position 2"],
  ["an entry a day from its deadline", entry("a", 1, "requested", { deadline_ms: NOW + 30 * 60 * 60_000 }), "In merge queue, deadline Thursday, position 1"],
  ["a removal that may have merged", entry("a", 2, "removed", { reason: POSSIBLE_MERGE }), "Removed, may have merged, position 2"],
];

test("an entry due at the last moment a date can hold reads its deadline as a day", () => {
  assert.equal(entryDetail(entry("a", 1, "verifying", { deadline_ms: 8_640_000_000_000_000 }), NOW, "UTC"), "Verifying, deadline Sep 13, position 1");
});

for (const [name, value, expected] of DETAILS) {
  test(`${name} reads as ${expected}`, () => {
    assert.equal(entryDetail(value, NOW, "UTC"), expected);
  });
}

test("a removal replaces its entry and leaves the rest of the train", () => {
  const removal = { id: "land-search", state: "removed" as const, reason: POSSIBLE_MERGE, note: null, deadline_ms: null, has_possible_merge: true };
  const removed = withRemoval(PINNED_TRAIN, removal);
  assert.deepEqual(
    removed.entries.find((listed) => listed.id === "land-search"),
    { ...PINNED_TRAIN.entries.find((listed) => listed.id === "land-search"), ...removal },
  );
  assert.deepEqual(
    removed.entries.filter((listed) => listed.id !== "land-search"),
    PINNED_TRAIN.entries.filter((listed) => listed.id !== "land-search"),
  );
});

test("a project's train becomes a group of rows with marks, reasons and removal where the engine allows it", () => {
  const groups = trainGroups([fresh(PINNED_TRAIN)], [], () => "Atlas", NOW, "UTC");
  assert.equal(groups.length, 1);
  const [group] = groups;
  assert.equal(group.name, "Atlas");
  assert.equal(group.content.kind, "rows");
  if (group.content.kind !== "rows") return;
  const shown = (rows: typeof group.content.open) => rows.map((row) => [row.quest.title, row.detail, row.mark, row.reason?.text.slice(0, 15) ?? null, row.canRemove]);
  assert.deepEqual(shown(group.content.open), [
    ["Sign-in session expiry", "Waiting for you, position 5", "waiting", "task sign-in is", true],
    ["Search ranking", "Uncertain, position 6", "waiting", "its merge queue", true],
    ["Docs update", "Queued, position 7", "idle", null, true],
  ]);
  assert.deepEqual(shown(group.content.ended), [
    ["Export speed", "Failed, position 4", "waiting", "the remote reje", false],
    ["Login timeout fix", "Landed, position 3", "done", null, false],
  ]);
  assert.deepEqual(group.content.open[0].quest, { taskId: "sign-in", title: "Sign-in session expiry" });
  const links = (rows: typeof group.content.open) => rows.map((row) => [row.id, row.checks, row.pullRequestUrl]);
  assert.deepEqual(links([...group.content.open, ...group.content.ended]), [
    ["land-sign-in", "passed", "https://github.com/acme/atlas/pull/44"],
    ["land-search", "not_run", "https://github.com/acme/atlas/pull/45"],
    ["land-docs", "not_run", null],
    ["land-export", "failed", null],
    ["land-login", "passed", "https://github.com/acme/atlas/pull/41"],
  ]);
});

test("a train that lists no entry but counts more open ones still says how many", () => {
  const groups = trainGroups([fresh(train("atlas", [], 101))], [], () => "Atlas", NOW);
  assert.deepEqual(groups, [{ projectId: "atlas", name: "Atlas", content: { kind: "rows", hold: null, open: [], moreOpen: 101, ended: [], outOfDate: null } }]);
});

test("an entry taking the default branch's newest tip reads as updating, works, and offers no removal, since the engine will not interrupt it", () => {
  const [group] = trainGroups([fresh(train("atlas", [entry("a", 1, "updating", { head: "ab".repeat(20) })]))], [], (id) => id, NOW);
  assert.ok(group.content.kind === "rows");
  assert.deepEqual(
    group.content.open.map((row) => [row.detail, row.mark, row.canRemove]),
    [["Updating, position 1", "working", false]],
  );
});

test("a train with entries the engine did not list says how many more are open", () => {
  const [group] = trainGroups([fresh(train("atlas", [entry("a", 1, "queued")], 3))], [], (id) => id, NOW);
  assert.deepEqual(group.content.kind === "rows" && group.content.moreOpen, 3);
});

test("a train never read is one error line, and an empty train shows nothing", () => {
  const groups = trainGroups([{ projectId: "atlas", train: null, readFailure: "The controller returned a merge train this screen does not understand." }, fresh(train("studio", []))], [], (id) => id, NOW);
  assert.deepEqual(groups, [{ projectId: "atlas", name: "atlas", content: { kind: "error", message: "The controller returned a merge train this screen does not understand." } }]);
});

test("a train whose latest read failed keeps its last good rows, says it may be out of date, and offers no removal", () => {
  const [group] = trainGroups([stale(PINNED_TRAIN, "Request failed (404).")], [], () => "Atlas", NOW);
  assert.ok(group.content.kind === "rows");
  assert.equal(group.content.outOfDate, "Possibly out of date: Request failed (404).");
  assert.deepEqual(
    [...group.content.open, ...group.content.ended].map((row) => [row.quest.title, row.canRemove]),
    [
      ["Sign-in session expiry", false],
      ["Search ranking", false],
      ["Docs update", false],
      ["Export speed", false],
      ["Login timeout fix", false],
    ],
  );
});

test("an empty train whose latest read failed still says it may be out of date", () => {
  const [group] = trainGroups([stale(train("atlas", []), "The controller did not answer")], [], () => "Atlas", NOW);
  assert.deepEqual(group.content, { kind: "rows", hold: null, open: [], moreOpen: 0, ended: [], outOfDate: "Possibly out of date: The controller did not answer" });
});

const HOLD: Hold = { reason: "the default branch is broken until the release fix lands", held_at_ms: Date.UTC(2026, 11, 9, 9, 5) };

test("a held train's group says since when it is held and the engine's reason, and its entries keep their own words", () => {
  const [group] = trainGroups([fresh(PINNED_TRAIN)], [], () => "Atlas", NOW, "UTC");
  assert.ok(group.content.kind === "rows");
  assert.deepEqual(group.content.hold, { since: "Dec 9, 2025, 11:33 AM", reason: "the default branch is broken until the release fix lands" });
  assert.deepEqual(
    [...group.content.open, ...group.content.ended].map((row) => row.detail),
    ["Waiting for you, position 5", "Uncertain, position 6", "Queued, position 7", "Failed, position 4", "Landed, position 3"],
  );
});

const HOLDS: readonly (readonly [string, Hold | null, ReturnType<typeof trainGroups>[number]["content"]])[] = [
  ["a held train with no entries", HOLD, { kind: "rows", hold: { since: "Dec 9, 2026, 9:05 AM", reason: HOLD.reason }, open: [], moreOpen: 0, ended: [], outOfDate: null }],
  ["a held train whose reason has no visible character", { ...HOLD, reason: "​ㅤ" }, { kind: "rows", hold: { since: "Dec 9, 2026, 9:05 AM", reason: null }, open: [], moreOpen: 0, ended: [], outOfDate: null }],
  ["a train held at the first moment", { ...HOLD, held_at_ms: 0 }, { kind: "rows", hold: { since: "Jan 1, 1970, 12:00 AM", reason: HOLD.reason }, open: [], moreOpen: 0, ended: [], outOfDate: null }],
];

for (const [name, hold, content] of HOLDS) {
  test(`${name} is shown as its own group`, () => {
    assert.deepEqual(trainGroups([fresh(train("atlas", [], 0, hold))], [], () => "Atlas", NOW, "UTC"), [{ projectId: "atlas", name: "Atlas", content }]);
  });
}

test("the desktop Git tile can hold an empty train before the first landing", () => {
  const trains = [fresh(train("atlas", []))];
  assert.deepEqual(trainGroups(trains, [], String, NOW), []);
  assert.deepEqual(trainGroups(trains, [], String, NOW, "UTC", true), [
    { projectId: "atlas", name: "atlas", content: { kind: "rows", hold: null, open: [], moreOpen: 0, ended: [], outOfDate: null } },
  ]);
});

test("a train that is not held has no hold line", () => {
  const [group] = trainGroups([fresh(train("atlas", [entry("a", 1, "queued")]))], [], () => "Atlas", NOW, "UTC");
  assert.ok(group.content.kind === "rows");
  assert.equal(group.content.hold, null);
});

test("a held train whose latest read failed keeps its hold line and says it may be out of date", () => {
  const [group] = trainGroups([stale(train("atlas", [], 0, HOLD), "The controller did not answer")], [], () => "Atlas", NOW, "UTC");
  assert.ok(group.content.kind === "rows");
  assert.deepEqual(group.content.hold, { since: "Dec 9, 2026, 9:05 AM", reason: HOLD.reason });
  assert.equal(group.content.outOfDate, "Possibly out of date: The controller did not answer");
});

test("a held train's entries still need the owner as their own states say", () => {
  const held = train("atlas", [entry("a", 1, "awaiting_owner"), entry("b", 2, "merging")], 0, HOLD);
  assert.deepEqual(
    landingNeeds([fresh(held)], []).map((need) => [need.entry.id, need.need]),
    [["a", "awaiting_owner"]],
  );
});

test("a failure the quest has landed again since keeps its own mark and needs nobody", () => {
  const [group] = trainGroups([fresh(train("atlas", [entry("a", 1, "failed"), entry("b", 2, "landed", { task_id: "a" })]))], [], (id) => id, NOW);
  assert.deepEqual(group.content.kind === "rows" && group.content.ended.map((row) => row.mark), ["done", "failed"]);
});

test("a landing card names the quest, its project, what it needs and what the owner may do", () => {
  const [parked] = landingNeeds([fresh(PINNED_TRAIN)], []);
  assert.deepEqual(landingCardView(parked, "reviewer", "Atlas", NOW, "UTC"), {
    entryId: "land-sign-in",
    taskId: "sign-in",
    persona: "reviewer",
    title: "Sign-in session expiry",
    project: "Atlas",
    need: "Waits for your approval",
    detail: "Waiting for you, position 5",
    reason: { text: PINNED.entries[2].reason, isPossibleMerge: false },
    note: null,
    outOfDate: null,
    canRemove: true,
  });
});

test("a failed landing card offers no removal, since the engine has none for it", () => {
  const failed = landingNeeds([fresh(PINNED_TRAIN)], []).find((need) => need.need === "failed");
  assert.ok(failed);
  const view = landingCardView(failed, "general", "Atlas", NOW);
  assert.equal(view.need, "Did not land");
  assert.equal(view.canRemove, false);
  assert.equal(view.reason?.isPossibleMerge, false);
});

const read = (projectId: string, shown: Train): TrainRead => ({ projectId, outcome: { kind: "read", train: shown } });
const unserved = (projectId: string): TrainRead => ({ projectId, outcome: { kind: "unserved", message: "Request failed (404)." } });
const failed = (projectId: string): TrainRead => ({ projectId, outcome: { kind: "failed", message: "The controller did not answer" } });
const ATLAS = train("atlas", [entry("a", 1, "queued")]);
const STUDIO = train("studio", [entry("b", 1, "queued")]);
const states = (book: TrainBook) => book.trains.map((shown) => [shown.projectId, shown.readFailure ?? "ready"]);

test("an engine whose every project answers that it has no train shows no train and no error", () => {
  const book = nextTrainBook(NO_TRAIN_BOOK, [unserved("atlas"), unserved("studio")]);
  assert.deepEqual(book, { hasReadTrain: false, trains: [] });
});

test("an engine is asked again after it answered that it has no train, and is seen once it answers", () => {
  const empty = nextTrainBook(NO_TRAIN_BOOK, [unserved("atlas"), unserved("studio")]);
  const back = nextTrainBook(empty, [read("atlas", ATLAS), read("studio", STUDIO)]);
  assert.equal(back.hasReadTrain, true);
  assert.deepEqual(states(back), [["atlas", "ready"], ["studio", "ready"]]);
});

test("one project's good read is kept when another project's read fails", () => {
  assert.deepEqual(states(nextTrainBook(NO_TRAIN_BOOK, [read("atlas", ATLAS), failed("studio")])), [["atlas", "ready"], ["studio", "The controller did not answer"]]);
  assert.deepEqual(states(nextTrainBook(NO_TRAIN_BOOK, [read("atlas", ATLAS), unserved("studio")])), [["atlas", "ready"], ["studio", "Request failed (404)."]]);
});

test("once a train has been read, a later answer that there is none is an error in that project's group", () => {
  const seen = nextTrainBook(NO_TRAIN_BOOK, [read("atlas", ATLAS), read("studio", STUDIO)]);
  const gone = nextTrainBook(seen, [unserved("atlas"), unserved("studio")]);
  assert.equal(gone.hasReadTrain, true);
  assert.deepEqual(states(gone), [["atlas", "Request failed (404)."], ["studio", "Request failed (404)."]]);
});

test("an engine that answers no train for one project and fails for another is not taken for one without trains", () => {
  assert.deepEqual(states(nextTrainBook(NO_TRAIN_BOOK, [unserved("atlas"), failed("studio")])), [["atlas", "Request failed (404)."], ["studio", "The controller did not answer"]]);
});

test("no project means no train", () => {
  assert.deepEqual(nextTrainBook(NO_TRAIN_BOOK, []), { hasReadTrain: false, trains: [] });
});

test("a project whose read fails after a good one keeps its last good train", () => {
  const seen = nextTrainBook(NO_TRAIN_BOOK, [read("atlas", ATLAS), read("studio", STUDIO)]);
  const later = nextTrainBook(seen, [failed("atlas"), read("studio", STUDIO)]);
  assert.deepEqual(later.trains, [
    { projectId: "atlas", train: ATLAS, readFailure: "The controller did not answer" },
    { projectId: "studio", train: STUDIO, readFailure: null },
  ]);
  const again = nextTrainBook(later, [unserved("atlas"), read("studio", STUDIO)]);
  assert.deepEqual(again.trains[0], { projectId: "atlas", train: ATLAS, readFailure: "Request failed (404)." });
});

test("a project never read that fails has no train to keep", () => {
  assert.deepEqual(nextTrainBook(NO_TRAIN_BOOK, [failed("atlas"), read("studio", STUDIO)]).trains[0], { projectId: "atlas", train: null, readFailure: "The controller did not answer" });
});
