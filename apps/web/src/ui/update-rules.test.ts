import test from "node:test";
import assert from "node:assert/strict";
import { AGENT_UPDATE, APP_UPDATE, PROGRAM_UPDATE, UPDATES_IN_FLIGHT, UPDATES_NONE, UPDATES_SEVERAL, UPDATES_WITH_PROGRAM } from "../gallery/settings-fixtures.ts";
import type { PendingUpdate } from "../settings-api.ts";
import { appStatus, isAppliedElsewhere, orderUpdates, readyUpdates, updateActionLabel, updateDetail, updateKey, updateNotice, updateStateLabel } from "./update-rules.ts";

const NOW = Date.UTC(2026, 11, 8, 12);

const part = (kind: PendingUpdate["kind"], name: string): PendingUpdate => ({ ...AGENT_UPDATE, kind, id: name.toLowerCase(), name });

test("orderUpdates puts the app first, then agents, then the rest", () => {
  assert.deepEqual(orderUpdates(UPDATES_SEVERAL.updates).map((update) => update.kind), ["app", "agent", "connector"]);
});

test("orderUpdates orders each kind by name and the rest together", () => {
  const mixed = [part("browser", "Chromium"), part("agent", "Pi"), part("terminal_service", "Herdr Core"), part("connector", "GitHub"), part("agent", "Codex"), part("app", "Goblins")];
  assert.deepEqual(orderUpdates(mixed).map((update) => update.name), ["Goblins", "Codex", "Pi", "Chromium", "GitHub", "Herdr Core"]);
});

test("orderUpdates leaves the reported list untouched", () => {
  const reported = [...UPDATES_SEVERAL.updates];
  orderUpdates(UPDATES_SEVERAL.updates);
  assert.deepEqual(UPDATES_SEVERAL.updates, reported);
});

const STATES: readonly { state: PendingUpdate["state"]; label: string; action: string | null }[] = [
  { state: "ready", label: "ready", action: "Update" },
  { state: "applying", label: "installing", action: null },
  { state: "waiting", label: "waiting", action: null },
  { state: "failed", label: "rolled back", action: "Retry" },
  { state: "elsewhere", label: "updated outside Goblins", action: null },
];
for (const { state, label, action } of STATES) {
  test(`a ${state} update is labelled "${label}" and offers ${action ?? "no action"}`, () => {
    assert.equal(updateStateLabel(state), label);
    assert.equal(updateActionLabel({ ...AGENT_UPDATE, state }), action);
  });
}

test("updateDetail names the new version and what changed", () => {
  assert.equal(updateDetail(AGENT_UPDATE), "0.148.0 is ready, resume survives compaction");
});

test("updateDetail says when an update needs a restart", () => {
  assert.equal(updateDetail(APP_UPDATE), "2.0.1 is ready, faster tile resize, needs a restart");
});

test("updateDetail says only that an update is ready when the publisher gave no summary", () => {
  assert.equal(updateDetail({ ...AGENT_UPDATE, summary: "" }), "0.148.0 is ready");
});

test("updateDetail reads where an update in flight stands", () => {
  assert.deepEqual(UPDATES_IN_FLIGHT.updates.map(updateDetail), [
    "installing 0.148.0",
    "0.1.24 waits for a quiet moment",
    "132.0 rolled back, its check opened no page in 30 seconds",
  ]);
});

test("a new adapter waiting for sign-in keeps the sign-in instruction", () => {
  const waiting = { ...AGENT_UPDATE, state: "waiting" as const, reason: "sign in to the new version" };
  assert.equal(updateDetail(waiting), "0.148.0, sign in to the new version");
});

test("appStatus says when the checker last looked while nothing is pending", () => {
  assert.equal(appStatus(UPDATES_NONE, NOW), "up to date, checked 2 hours ago");
  assert.equal(appStatus({ ...UPDATES_NONE, checked_at_ms: null }, NOW), "not checked yet");
});

test("an unchecked app shows why even beside a ready adapter", () => {
  const report = { ...UPDATES_NONE, updates: [AGENT_UPDATE], unchecked: [
    { kind: "app" as const, id: "goblins", name: "Goblins", part: "release" as const, installed_version: "2.0.0-3", reason: "The manifest was unavailable" },
  ] };
  assert.equal(appStatus(report, NOW), "The manifest was unavailable");
});

test("appStatus says only that the app is up to date while other parts have updates", () => {
  assert.equal(appStatus({ ...UPDATES_NONE, updates: [AGENT_UPDATE] }, NOW), "up to date");
});

test("updateNotice names a single update, what changed and its one action", () => {
  assert.deepEqual(updateNotice([AGENT_UPDATE]), { title: "Codex 0.148.0", detail: "resume survives compaction", actionLabel: "Update" });
});

test("updateNotice counts several updates and names them in order", () => {
  assert.deepEqual(updateNotice(UPDATES_SEVERAL.updates), { title: "3 updates ready", detail: "Goblins, Codex, and GitHub", actionLabel: "Open" });
});

test("updateNotice is silent when nothing is ready to apply", () => {
  assert.equal(updateNotice([]), null);
  assert.equal(updateNotice(UPDATES_IN_FLIGHT.updates), null);
});

test("the pinned tools have their own update actions", () => {
  for (const kind of ["terminal_service", "browser"] as const) {
    const tool = { ...part(kind, "Tool"), part: "program" as const };
    assert.equal(updateActionLabel(tool), "Update");
    assert.deepEqual(readyUpdates([tool]), [tool]);
  }
});

test("an agent's program names both versions and what updates it, and offers no action", () => {
  assert.equal(updateDetail(PROGRAM_UPDATE), "0.177.1 is out, Goblins does not run this program's own update yet; it updates with: codex update");
  assert.equal(updateActionLabel(PROGRAM_UPDATE), null);
  assert.equal(isAppliedElsewhere(PROGRAM_UPDATE), true);
});

test("a program row never reads as waiting for a quiet moment, whatever state an engine gives it", () => {
  for (const state of ["ready", "applying", "waiting", "failed"] as const) {
    const program = { ...PROGRAM_UPDATE, state };
    assert.equal(updateActionLabel(program), null, state);
    assert.equal(updateDetail(program), updateDetail(PROGRAM_UPDATE), state);
  }
});

test("a program row is neither applied with the rest nor counted in the notice", () => {
  const readyProgram = { ...PROGRAM_UPDATE, state: "ready" as const };
  assert.deepEqual(readyUpdates([...UPDATES_WITH_PROGRAM.updates, readyProgram]).map(updateKey), ["agent-codex-adapter"]);
  assert.deepEqual(updateNotice(UPDATES_WITH_PROGRAM.updates), { title: "Codex 0.148.0", detail: "resume survives compaction", actionLabel: "Update" });
  assert.equal(updateNotice([PROGRAM_UPDATE]), null);
});

test("an agent's adapter and program rows have their own keys, and a row without a part keeps one", () => {
  const keys = UPDATES_WITH_PROGRAM.updates.map(updateKey);
  assert.deepEqual(keys, ["agent-codex-program", "agent-codex-adapter"]);
  assert.equal(updateKey(AGENT_UPDATE), "agent-codex-whole");
});
