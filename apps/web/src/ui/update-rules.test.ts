import test from "node:test";
import assert from "node:assert/strict";
import { AGENT_UPDATE, APP_UPDATE, UPDATES_IN_FLIGHT, UPDATES_NONE, UPDATES_SEVERAL } from "../gallery/settings-fixtures.ts";
import type { PendingUpdate } from "../settings-api.ts";
import { appStatus, orderUpdates, updateActionLabel, updateDetail, updateNotice, updateStateLabel } from "./update-rules.ts";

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
];
for (const { state, label, action } of STATES) {
  test(`a ${state} update is labelled "${label}" and offers ${action ?? "no action"}`, () => {
    assert.equal(updateStateLabel(state), label);
    assert.equal(updateActionLabel(state), action);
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

test("appStatus says when the checker last looked while nothing is pending", () => {
  assert.equal(appStatus(UPDATES_NONE, NOW), "up to date, checked 2 hours ago");
  assert.equal(appStatus({ ...UPDATES_NONE, checked_at_ms: null }, NOW), "not checked yet");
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
