import test from "node:test";
import assert from "node:assert/strict";
import { GOBLIN_ACTIVITIES, type GoblinActivity } from "./sprite-layout.ts";
import { goblinActivity, workingLineText, type ActivityEvent } from "./working-phase.ts";

test("workingLineText keeps the harness's own word while working", () => {
  assert.deepEqual(workingLineText({ kind: "working", word: "Forging" }), { word: "Forging" });
});

test("workingLineText names compacting and stopping", () => {
  assert.deepEqual(workingLineText({ kind: "compacting" }), { word: "Compacting" });
  assert.deepEqual(workingLineText({ kind: "stopping" }), { word: "Stopping" });
});

test("workingLineText gives a retry its attempt and reason", () => {
  assert.deepEqual(workingLineText({ kind: "retrying", attempt: 2, limit: 5, reason: "rate limited" }), {
    word: "Retrying",
    note: "attempt 2 of 5, rate limited",
  });
});

const STATE_CASES: readonly { state: string; expected: GoblinActivity }[] = [
  { state: "working", expected: "thinking" },
  { state: "running", expected: "thinking" },
  { state: "queued", expected: "idle" },
  { state: "stopping", expected: "idle" },
  { state: "cancelling", expected: "idle" },
  { state: "retrying", expected: "idle" },
  { state: "compacting", expected: "reading" },
  { state: "completed", expected: "done" },
  { state: "failed", expected: "failed" },
];

for (const { state, expected } of STATE_CASES) {
  test(`goblinActivity shows a ${state} turn with no event as ${expected}`, () => {
    assert.equal(goblinActivity(state), expected);
  });
}

const tool = (kind: "tool_start" | "tool_update", data: Record<string, unknown>): ActivityEvent => ({ kind, data });

const EVENT_CASES: readonly { name: string; event: ActivityEvent; expected: GoblinActivity }[] = [
  { name: "a thought", event: { kind: "thought_delta" }, expected: "thinking" },
  { name: "a tool that reads", event: tool("tool_start", { id: "t1", name: "Read notes", kind: "read" }), expected: "reading" },
  { name: "a tool that edits", event: tool("tool_start", { id: "t1", name: "Edit notes", kind: "edit" }), expected: "running" },
  { name: "a tool that deletes", event: tool("tool_start", { kind: "delete" }), expected: "running" },
  { name: "a tool that moves", event: tool("tool_start", { kind: "move" }), expected: "running" },
  { name: "a command", event: tool("tool_start", { kind: "execute", tool: "Bash" }), expected: "running" },
  { name: "a search", event: tool("tool_start", { kind: "search", tool: "Grep" }), expected: "searching" },
  { name: "a fetch", event: tool("tool_start", { kind: "fetch" }), expected: "searching" },
  { name: "a tool that thinks", event: tool("tool_start", { kind: "think" }), expected: "thinking" },
  { name: "a connector call of no known kind", event: tool("tool_start", { kind: "other", tool: "mcp__github__search_issues" }), expected: "searching" },
  { name: "a tool named with no kind", event: tool("tool_start", { name: "bash" }), expected: "running" },
  { name: "a tool named by its command", event: tool("tool_start", { name: "Grep login" }), expected: "searching" },
  { name: "a tool of a kind and name not known", event: tool("tool_start", { kind: "other", tool: "juggle" }), expected: "thinking" },
  { name: "a tool named like an object method", event: tool("tool_start", { name: "constructor" }), expected: "thinking" },
  { name: "a tool still running", event: tool("tool_update", { id: "t1", status: "in_progress", kind: "execute" }), expected: "running" },
  { name: "a tool that ended", event: { kind: "tool_end", data: { id: "t1", status: "completed" } }, expected: "thinking" },
  { name: "a plan", event: { kind: "agent_plan", data: { entries: [] } }, expected: "thinking" },
  { name: "a compaction under way", event: { kind: "compaction", data: { id: "c1", status: "in_progress" } }, expected: "reading" },
  { name: "a compaction that finished", event: { kind: "compaction", data: { id: "c1", status: "completed" } }, expected: "thinking" },
  { name: "a helper", event: { kind: "subagent", data: { session_id: "child-1", title: "Helper" } }, expected: "searching" },
  { name: "a notice", event: { kind: "notice", data: { severity: "warning", title: "Rate limited" } }, expected: "idle" },
  { name: "a permission request", event: { kind: "permission_requested", data: { id: "p1" } }, expected: "waiting" },
  { name: "a kind not known", event: { kind: "session_message_delta" }, expected: "thinking" },
  { name: "an event with no data", event: { kind: "tool_start" }, expected: "thinking" },
];

for (const { name, event, expected } of EVENT_CASES) {
  test(`goblinActivity shows ${name} as ${expected} while the turn works`, () => {
    assert.equal(goblinActivity("working", event), expected);
    assert.equal(goblinActivity("running", event), expected);
  });
}

test("goblinActivity lets the state of the turn outrank its last event", () => {
  const command = tool("tool_start", { kind: "execute" });
  assert.equal(goblinActivity("completed", command), "done");
  assert.equal(goblinActivity("failed", command), "failed");
  assert.equal(goblinActivity("queued", command), "idle");
  assert.equal(goblinActivity("stopping", command), "idle");
});

test("goblinActivity treats a state it does not know as working", () => {
  assert.equal(goblinActivity("preparing"), "thinking");
  assert.equal(goblinActivity("preparing", tool("tool_start", { kind: "read" })), "reading");
});

test("every activity can be reached from a state or an event", () => {
  const reached = new Set([...STATE_CASES.map((entry) => entry.expected), ...EVENT_CASES.map((entry) => entry.expected)]);
  assert.deepEqual([...reached].sort(), [...GOBLIN_ACTIVITIES].sort());
});
