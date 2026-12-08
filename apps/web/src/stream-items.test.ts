import test from "node:test";
import assert from "node:assert/strict";
import { describeTool, FOLD_MIN_TOOLS, formatDuration, streamBlocks, toWords, turnStreamItems, turnWorkingPhase, type StreamItem, type StreamTurn } from "./stream-items.ts";
import type { ChatEvent } from "./workspace-api";

const TURN: StreamTurn = { id: "turn", text: "Fix the login tests", state: "completed", error: null };

function journal(rows: readonly { kind: string; text?: string; data?: Record<string, unknown>; at?: number }[]): ChatEvent[] {
  return rows.map((row, index) => ({
    seq: index + 1,
    turn_id: TURN.id,
    kind: row.kind,
    text: row.text ?? null,
    data: row.data ?? {},
    created_at_ms: row.at ?? 0,
  }));
}

const kinds = (items: readonly StreamItem[]) => items.map((item) => item.kind);
const reply = (items: readonly StreamItem[]) => items.slice(1);

test("a turn always opens with what the owner asked", () => {
  const [first] = turnStreamItems(TURN, journal([{ kind: "message", text: "Done." }]));
  assert.deepEqual(first, { kind: "user", id: "turn:user", text: "Fix the login tests" });
});

test("a final message replaces its own draft deltas", () => {
  const items = turnStreamItems(TURN, journal([{ kind: "text_delta", text: "Here is the " }, { kind: "text_delta", text: "chan" }, { kind: "message", text: "Here is the change." }]));
  assert.deepEqual(reply(items), [{ kind: "text", id: "turn:1:0", text: "Here is the change." }]);
});

test("text before and after a tool stays in order around its row", () => {
  const items = turnStreamItems(
    { ...TURN, state: "running" },
    journal([
      { kind: "text_delta", text: "Looking." },
      { kind: "tool_start", data: { id: "a", name: "Read" } },
      { kind: "tool_end", data: { id: "a" } },
      { kind: "text_delta", text: "Found it." },
    ]),
  );
  assert.deepEqual(kinds(reply(items)), ["text", "action", "text", "working"]);
});

test("a provider result that repeats the last message is not shown twice", () => {
  const items = turnStreamItems(TURN, journal([{ kind: "message", text: "All green." }, { kind: "usage", data: { input_tokens: 3 } }, { kind: "message", text: "All green.\n" }]));
  assert.deepEqual(kinds(reply(items)), ["text"]);
});

test("separate messages without deltas each keep their place", () => {
  const items = turnStreamItems(TURN, journal([{ kind: "message", text: "First." }, { kind: "message", text: "Second." }]));
  assert.deepEqual(
    reply(items).map((item) => (item.kind === "text" ? item.text : item.kind)),
    ["First.", "Second."],
  );
});

test("a tool row reports its duration from the journal clock and its failure", () => {
  const items = turnStreamItems(
    { ...TURN, state: "running" },
    journal([
      { kind: "tool_start", data: { id: "a", name: "Bash" }, at: 1000 },
      { kind: "tool_end", data: { id: "a", is_error: true }, at: 4400 },
    ]),
  );
  assert.deepEqual(reply(items)[0], { kind: "action", id: "turn:1", icon: "terminal", verb: "Run", target: "", status: "failed", durationMs: 3400 });
});

test("a tool update renames a running row and leaves it running", () => {
  const items = turnStreamItems(
    { ...TURN, state: "running" },
    journal([
      { kind: "tool_start", data: { id: "a", name: "Tool" } },
      { kind: "tool_update", data: { id: "a", name: "Read src/auth/session.rs", status: "in_progress" } },
    ]),
  );
  assert.deepEqual(reply(items)[0], { kind: "action", id: "turn:1", icon: "file", verb: "Read", target: "src/auth/session.rs", status: "running" });
});

test("a tool end with no start is still one finished row", () => {
  const items = turnStreamItems(TURN, journal([{ kind: "tool_end", text: "cargo check", data: { exit_code: 0 } }]));
  assert.deepEqual(reply(items), [{ kind: "action", id: "turn:1", icon: "wrench", verb: "Tool", target: "cargo check", status: "done" }]);
});

test("a nonzero exit code is a failed row", () => {
  const items = turnStreamItems(TURN, journal([{ kind: "tool_end", text: "cargo check", data: { exit_code: 101 } }]));
  const [row] = reply(items);
  assert.equal(row.kind === "action" && row.status, "failed");
});

const TOOL_CASES: readonly { name: string | undefined; text?: string; expected: ReturnType<typeof describeTool> }[] = [
  { name: "mcp__github__search_issues", expected: { kind: "connector", server: "github", tool: "Search issues" } },
  { name: "Edit", expected: { kind: "action", icon: "edit", verb: "Edit", target: "" } },
  { name: "command_execution", expected: { kind: "action", icon: "terminal", verb: "Run", target: "" } },
  { name: "Run cargo test login", expected: { kind: "action", icon: "terminal", verb: "Run", target: "cargo test login" } },
  { name: "TodoWrite", expected: { kind: "action", icon: "task", verb: "Plan", target: "" } },
  { name: "Summon familiar", expected: { kind: "action", icon: "wrench", verb: "Summon familiar", target: "" } },
  { name: undefined, text: "cargo check", expected: { kind: "action", icon: "wrench", verb: "Tool", target: "cargo check" } },
];

for (const { name, text, expected } of TOOL_CASES) {
  test(`describeTool reads ${JSON.stringify(name)}`, () => {
    assert.deepEqual(describeTool(name, text), expected);
  });
}

test("a connector call becomes a connector row", () => {
  const items = turnStreamItems(
    { ...TURN, state: "running" },
    journal([
      { kind: "tool_start", data: { id: "a", name: "mcp__github__search_issues" }, at: 0 },
      { kind: "tool_end", data: { id: "a" }, at: 800 },
    ]),
  );
  assert.deepEqual(reply(items)[0], { kind: "connector", id: "turn:1", server: "github", tool: "Search issues", status: "done", durationMs: 800 });
});

function finishedTools(count: number) {
  return Array.from({ length: count }, (_, index) => [
    { kind: "tool_start", data: { id: `tool-${index}`, name: "Read" } },
    { kind: "tool_end", data: { id: `tool-${index}` } },
  ]).flat();
}

test("a settled turn folds a long run of finished actions into one line with its rows", () => {
  const items = turnStreamItems(TURN, journal([...finishedTools(FOLD_MIN_TOOLS), { kind: "message", text: "Done." }]));
  const [fold, text] = reply(items);
  assert.equal(fold.kind, "fold");
  assert.equal(fold.kind === "fold" && fold.tools.length, FOLD_MIN_TOOLS);
  assert.equal(text.kind, "text");
});

test("a short run, a running turn and a failed action are never folded", () => {
  assert.deepEqual(kinds(reply(turnStreamItems(TURN, journal(finishedTools(FOLD_MIN_TOOLS - 1))))), ["action", "action"]);
  assert.ok(!kinds(turnStreamItems({ ...TURN, state: "running" }, journal(finishedTools(FOLD_MIN_TOOLS)))).includes("fold"));
  const withFailure = journal([...finishedTools(2), { kind: "tool_end", data: { id: "x", name: "Bash", is_error: true } }, ...finishedTools(1)]);
  assert.deepEqual(kinds(reply(turnStreamItems(TURN, withFailure))), ["action", "action", "action", "action"]);
});

test("adjacent tool rows share one block and other items stand alone", () => {
  const items = turnStreamItems({ ...TURN, state: "running" }, journal([...finishedTools(2), { kind: "text_delta", text: "Next." }, ...finishedTools(1)]));
  const blocks = streamBlocks(items);
  assert.deepEqual(blocks.map((block) => block.kind), ["user", "tools", "text", "tools", "working"]);
  assert.equal(blocks[1].kind === "tools" && blocks[1].tools.length, 2);
});

test("the latest plan snapshot replaces the earlier one where the plan first appeared", () => {
  const items = turnStreamItems(
    { ...TURN, state: "running" },
    journal([
      { kind: "agent_plan", data: { entries: [{ content: "Read", status: "in_progress" }, { content: "Fix", status: "pending" }], truncated: false } },
      { kind: "text_delta", text: "Reading." },
      { kind: "agent_plan", data: { entries: [{ content: "Read", status: "completed" }, { content: "Fix", status: "in_progress" }, { content: 4, status: "pending" }], truncated: true } },
    ]),
  );
  assert.deepEqual(reply(items)[0], {
    kind: "plan",
    id: "turn:1",
    steps: [
      { label: "Read", status: "done" },
      { label: "Fix", status: "current" },
    ],
    hasMoreSteps: true,
  });
  assert.deepEqual(kinds(reply(items)), ["plan", "text", "working"]);
});

const PERMISSION_CASES: readonly { name: string; state: string; response?: string; expected: string }[] = [
  { name: "waits while its turn runs", state: "running", expected: "waiting" },
  { name: "is answered once a selection is prepared", state: "running", response: "selection_prepared", expected: "answered" },
  { name: "is cancelled when the response says so", state: "completed", response: "cancelled", expected: "cancelled" },
  { name: "has expired when its turn ended unanswered", state: "completed", expected: "expired" },
];

for (const { name, state, response, expected } of PERMISSION_CASES) {
  test(`a permission request ${name}`, () => {
    const rows: { kind: string; data: Record<string, unknown> }[] = [{ kind: "permission_requested", data: { id: "request", title: "Run scoped tests" } }];
    if (response) rows.push({ kind: "permission_response", data: { id: "request", disposition: response } });
    const [permission] = reply(turnStreamItems({ ...TURN, state }, journal(rows)));
    assert.deepEqual(permission, { kind: "permission", id: "turn:1", requestId: "request", title: "Run scoped tests", state: expected });
  });
}

test("an event kind the shell does not know is a visible row naming it, merged while it repeats", () => {
  const items = turnStreamItems(TURN, journal([{ kind: "thought_chunk", text: "Hm" }, { kind: "thought_chunk", text: "m." }, { kind: "message", text: "Done." }, { kind: "terminal_output" }]));
  assert.deepEqual(reply(items), [
    { kind: "unknown", id: "turn:1", eventKind: "thought_chunk", count: 2, text: "Hmm." },
    { kind: "text", id: "turn:3:0", text: "Done." },
    { kind: "unknown", id: "turn:4", eventKind: "terminal_output", count: 1, text: "" },
  ]);
});

test("session bookkeeping kinds add no rows", () => {
  const silent = ["session", "usage", "context_usage", "acp_capabilities", "configuration", "acp_config_options"].map((kind) => ({ kind }));
  assert.deepEqual(kinds(reply(turnStreamItems(TURN, journal([...silent, { kind: "message", text: "Done." }])))), ["text"]);
});

test("artifacts render where the goblin produced them, between its sentences", () => {
  const metrics = JSON.stringify({ version: 1, kind: "metrics", title: "Suite", items: [{ label: "passed", value: "14" }] });
  const message = ["Before.", "```goblin-ui", metrics, "```", "After.", "```goblin-ui", "{not json", "```", "```a2ui", "{}", "```"].join("\n");
  const items = reply(turnStreamItems(TURN, journal([{ kind: "message", text: message }])));
  assert.deepEqual(kinds(items), ["text", "artifact", "text", "note", "note"]);
  assert.equal(items[1].kind === "artifact" && items[1].widget.title, "Suite");
  assert.equal(items[3].kind === "note" && items[3].text, "Unreadable artifact");
  assert.equal(items[4].kind === "note" && items[4].text, "A2UI surface");
});

test("an artifact still arriving shows nothing until its fence closes", () => {
  const items = turnStreamItems({ ...TURN, state: "running" }, journal([{ kind: "text_delta", text: "Numbers:\n```goblin-ui\n{\"version\":1" }]));
  assert.deepEqual(kinds(reply(items)), ["text", "working"]);
});

const ENDING_CASES: readonly { state: string; error?: string; rows?: { kind: string; text?: string }[]; expected: readonly (readonly [string, string])[] }[] = [
  { state: "failed", error: "Provider exited 1", expected: [["danger", "Provider exited 1"]] },
  { state: "failed", expected: [["danger", "Turn failed"]] },
  { state: "failed", error: "Rate limited", rows: [{ kind: "error", text: "Rate limited" }], expected: [["danger", "Rate limited"]] },
  { state: "uncertain", expected: [["danger", "Ended without a confirmed result"]] },
  { state: "cancelled", expected: [["muted", "Stopped"]] },
  { state: "completed", expected: [["muted", "No reply recorded"]] },
  { state: "completed", rows: [{ kind: "permission_denied", text: "The provider declined one or more tool permissions." }], expected: [["muted", "The provider declined one or more tool permissions."]] },
];

for (const { state, error, rows = [], expected } of ENDING_CASES) {
  test(`a ${state} turn ends with ${JSON.stringify(expected.map(([, text]) => text))}`, () => {
    const notes = reply(turnStreamItems({ ...TURN, state, error: error ?? null }, journal(rows))).flatMap((item) => (item.kind === "note" ? [[item.tone, item.text]] : []));
    assert.deepEqual(notes, expected);
  });
}

const PHASE_CASES: readonly { state: string; expected: ReturnType<typeof turnWorkingPhase> }[] = [
  { state: "running", expected: { kind: "working", word: "Working" } },
  { state: "queued", expected: { kind: "working", word: "Queued" } },
  { state: "cancelling", expected: { kind: "stopping" } },
  { state: "completed", expected: null },
  { state: "uncertain", expected: null },
];

for (const { state, expected } of PHASE_CASES) {
  test(`a ${state} turn has the working line ${JSON.stringify(expected)}`, () => {
    assert.deepEqual(turnWorkingPhase(state), expected);
    const last = turnStreamItems({ ...TURN, state }, journal([{ kind: "text_delta", text: "Hi" }])).at(-1);
    assert.equal(last?.kind === "working", expected !== null);
  });
}

test("an empty journal on a running turn is the question and the working line", () => {
  assert.deepEqual(kinds(turnStreamItems({ ...TURN, state: "running" }, [])), ["user", "working"]);
});

const DURATION_CASES: readonly (readonly [number, string])[] = [
  [800, "0.8s"],
  [3400, "3.4s"],
  [12_400, "12s"],
  [125_000, "2m 5s"],
];

for (const [durationMs, expected] of DURATION_CASES) {
  test(`formatDuration writes ${durationMs}ms as ${expected}`, () => {
    assert.equal(formatDuration(durationMs), expected);
  });
}

test("toWords turns an identifier into a sentence-case phrase", () => {
  assert.equal(toWords("search_issues"), "Search issues");
  assert.equal(toWords("browser-tools"), "Browser tools");
});
