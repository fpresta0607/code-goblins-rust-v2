import test from "node:test";
import assert from "node:assert/strict";
import { describeTool, finishedMessage, FOLD_MIN_TOOLS, formatDuration, helperState, reportedCommands, streamBlocks, toWords, turnStreamItems, turnWorkingPhase, type StreamItem, type StreamTurn } from "./stream-items.ts";
import { readTurnBatch } from "./turn-observation.ts";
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

test("a wake the engine sends the CEO opens with a quiet note, never as the owner's words", () => {
  const wake: StreamTurn = { ...TURN, id: "ceo-wake-1f2e", text: "Goblins wake notice. The controller wrote this report automatically." };
  const items = turnStreamItems(wake, journal([{ kind: "message", text: "Pip finished." }]));
  assert.deepEqual(items[0], { kind: "note", id: "ceo-wake-1f2e:wake", tone: "muted", text: "Wake report" });
  assert.ok(!items.some((item) => item.kind === "user"));
  assert.deepEqual(kinds(reply(items)), ["text"]);
});

test("only a turn whose id starts with the wake prefix is a wake", () => {
  for (const id of ["wake-ceo-1", "ceo-wakes", "owner-ceo-wake-1"]) {
    assert.equal(turnStreamItems({ ...TURN, id }, [])[0].kind, "user", id);
  }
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

const UNENDED_CASES: readonly (readonly [string, string])[] = [
  ["running", "running"],
  ["cancelling", "running"],
  ["completed", "unfinished"],
  ["failed", "unfinished"],
  ["cancelled", "unfinished"],
];

for (const [state, expected] of UNENDED_CASES) {
  test(`a call that never reported its end in a ${state} turn is ${expected}`, () => {
    const [row] = reply(turnStreamItems({ ...TURN, state }, journal([{ kind: "tool_start", data: { id: "a", name: "Bash" } }])));
    assert.equal(row.kind === "action" && row.status, expected);
  });
}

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
  assert.deepEqual(kinds(items), ["text", "artifact", "text", "artifact", "artifact"]);
  assert.deepEqual(items[1].kind === "artifact" && items[1].part, { kind: "widget", widget: JSON.parse(metrics) });
  assert.deepEqual(items[3].kind === "artifact" && items[3].part, { kind: "invalid" });
  assert.deepEqual(items[4].kind === "artifact" && items[4].part, { kind: "a2ui", raw: "{}" });
});

const fenced = (label: string, body: string) => ["```" + label, body, "```"].join("\n");
const HOSTILE_ARTIFACTS: readonly (readonly [string, string])[] = [
  ["an SVG picture", fenced("goblin-ui", JSON.stringify({ version: 1, kind: "image", title: "Logo", path: "docs/logo.svg", sha256: "a".repeat(64) }))],
  ["an HTML body", fenced("goblin-ui", JSON.stringify({ version: 1, kind: "html", title: "Page", body: "<img src=x onerror=alert(1)>" }))],
  ["a remote address", fenced("goblin-ui", JSON.stringify({ version: 1, kind: "image", title: "Shot", path: "https://example.org/shot.png", sha256: "a".repeat(64) }))],
  ["an oversize widget", fenced("goblin-ui", JSON.stringify({ version: 1, kind: "table", title: "Rows", columns: ["Cell"], rows: Array.from({ length: 30 }, () => ["x".repeat(180)]) }).padEnd(25_000))],
  ["an oversize component", fenced("a2ui", "x".repeat(25_000))],
  ["an invalid widget", fenced("goblin-ui", "{not json")],
];

for (const [name, fence] of HOSTILE_ARTIFACTS) {
  test(`${name} in a message is drawn as an unreadable part and nothing else`, () => {
    const items = reply(turnStreamItems(TURN, journal([{ kind: "message", text: fence }])));
    assert.deepEqual(items, [{ kind: "artifact", id: "turn:1:0", part: { kind: "invalid" } }]);
  });
}

test("a component reaches the stream as its own words for the catalog to check", () => {
  const surface = '{"version":"v0.9.1","createSurface":{"surfaceId":"s","catalogId":"https://a2ui.org/specification/v0_9_1/catalogs/basic/catalog.json"}}';
  const items = reply(turnStreamItems(TURN, journal([{ kind: "message", text: fenced("a2ui", surface) }])));
  assert.deepEqual(items, [{ kind: "artifact", id: "turn:1:0", part: { kind: "a2ui", raw: surface } }]);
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

const ACTIVITY_CASES: readonly { name: string; state: string; rows: Parameters<typeof journal>[0]; activity: string }[] = [
  { name: "a running turn with nothing journaled", state: "running", rows: [], activity: "thinking" },
  { name: "a running turn that is writing", state: "running", rows: [{ kind: "text_delta", text: "On it" }], activity: "thinking" },
  { name: "a running turn reading a file", state: "running", rows: [{ kind: "tool_start", data: { id: "a", kind: "read", name: "Read src/auth.rs" } }], activity: "reading" },
  { name: "a running turn running a command", state: "running", rows: [{ kind: "tool_start", data: { id: "a", name: "Bash" } }], activity: "running" },
  { name: "a running turn calling a connector", state: "running", rows: [{ kind: "tool_start", data: { id: "a", name: "mcp__github__search_issues" } }], activity: "searching" },
  { name: "a running turn asking for permission", state: "running", rows: [{ kind: "permission_requested", data: { request_id: "p" } }], activity: "waiting" },
  { name: "a running turn whose newest row is a kind not known", state: "running", rows: [{ kind: "tool_start", data: { id: "a", name: "Bash" } }, { kind: "brand_new_kind" }], activity: "thinking" },
  { name: "a queued turn", state: "queued", rows: [], activity: "idle" },
  { name: "a turn being stopped", state: "cancelling", rows: [{ kind: "tool_start", data: { id: "a", name: "Bash" } }], activity: "idle" },
];

for (const { name, state, rows, activity } of ACTIVITY_CASES) {
  test(`the working goblin of ${name} acts out ${activity}`, () => {
    const last = turnStreamItems({ ...TURN, state }, journal(rows)).at(-1);
    assert.equal(last?.kind === "working" ? last.activity : null, activity);
  });
}

test("an empty journal on a running turn is the question and the working line", () => {
  assert.deepEqual(kinds(turnStreamItems({ ...TURN, state: "running" }, [])), ["user", "working"]);
});

const STEP = "Reading the login tests";
const STEP_CASES: readonly { name: string; state: string; rows: Parameters<typeof journal>[0]; expected: ReturnType<typeof turnWorkingPhase> }[] = [
  { name: "a running turn says the step its engine reported", state: "running", rows: [{ kind: "text_delta", text: "On it" }], expected: { kind: "working", word: STEP } },
  { name: "a running turn that is thinking says the reported step", state: "running", rows: [{ kind: "thought_delta", text: "Hm" }], expected: { kind: "working", word: STEP } },
  { name: "a turn that is compacting says so", state: "running", rows: [{ kind: "compaction", data: { status: "running" } }], expected: { kind: "compacting" } },
  { name: "a queued turn says it is queued", state: "queued", rows: [], expected: { kind: "working", word: "Queued" } },
  { name: "a turn being stopped says it is stopping", state: "cancelling", rows: [], expected: { kind: "stopping" } },
  { name: "a finished turn has no working line", state: "completed", rows: [{ kind: "message", text: "Done." }], expected: null },
];

for (const { name, state, rows, expected } of STEP_CASES) {
  test(`${name}, with a step reported`, () => {
    const last = turnStreamItems({ ...TURN, state }, journal(rows), STEP).at(-1);
    assert.deepEqual(last?.kind === "working" ? last.phase : null, expected);
  });
}

const FINISHED_CASES: readonly { name: string; state: string; rows: Parameters<typeof journal>[0]; expected: ReturnType<typeof finishedMessage> }[] = [
  {
    name: "a finished message is its words and the time its journal ended",
    state: "completed",
    rows: [
      { kind: "text_delta", text: "Found it.", at: 5000 },
      { kind: "tool_start", data: { id: "a", name: "Bash" }, at: 6000 },
      { kind: "tool_end", data: { id: "a" }, at: 7000 },
      { kind: "message", text: "Fixed.", at: 9000 },
    ],
    expected: { text: "Found it.\n\nFixed.", finishedAtMs: 9000 },
  },
  {
    name: "a picture in a finished message is not copied as text",
    state: "completed",
    rows: [{ kind: "message", text: ["Here.", "```goblin-ui", JSON.stringify({ version: 1, kind: "metrics", title: "Suite", items: [{ label: "passed", value: "14" }] }), "```"].join("\n"), at: 4000 }],
    expected: { text: "Here.", finishedAtMs: 4000 },
  },
  { name: "a running turn has not finished", state: "running", rows: [{ kind: "text_delta", text: "On it", at: 1000 }], expected: null },
  { name: "a finished turn with no words has no message", state: "completed", rows: [{ kind: "tool_start", data: { id: "a", name: "Bash" }, at: 1000 }, { kind: "tool_end", data: { id: "a" }, at: 2000 }], expected: null },
  { name: "a failed turn did not finish its message", state: "failed", rows: [{ kind: "text_delta", text: "Trying", at: 1000 }], expected: null },
  { name: "a stopped turn did not finish its message", state: "cancelled", rows: [{ kind: "text_delta", text: "Trying", at: 1000 }], expected: null },
];

for (const { name, state, rows, expected } of FINISHED_CASES) {
  test(name, () => {
    const turn = { ...TURN, state };
    const events = journal(rows);
    assert.deepEqual(finishedMessage(turn, turnStreamItems(turn, events), events), expected);
  });
}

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

const WORDS: readonly (readonly [string, string])[] = [
  ["search_issues", "Search issues"],
  ["browser-tools", "Browser tools"],
  ["browser_take_screenshot", "Browser take screenshot"],
  ["searchIssues", "Search issues"],
  ["listPullRequests", "List pull requests"],
  ["get_PR_status", "Get PR status"],
  ["files.read", "Files read"],
  ["Search_Issues", "Search issues"],
  ["__private__", "Private"],
  ["v2_list", "V2 list"],
  ["execute", "Execute"],
  ["", ""],
];

for (const [identifier, words] of WORDS) {
  test(`toWords reads ${JSON.stringify(identifier)} as ${JSON.stringify(words)}`, () => {
    assert.equal(toWords(identifier), words);
  });
}

const RUNNING: StreamTurn = { ...TURN, state: "running" };

test("thinking is one item with its text and how long it took", () => {
  const items = turnStreamItems(
    TURN,
    journal([
      { kind: "thought_delta", text: "The timer starts ", at: 1000 },
      { kind: "thought_delta", text: "too late.", at: 3000 },
      { kind: "text_delta", text: "Found it.", at: 7000 },
    ]),
  );
  assert.deepEqual(reply(items), [
    { kind: "thought", id: "turn:1", text: "The timer starts too late.", attachments: [], durationMs: 6000, isStreaming: false },
    { kind: "text", id: "turn:3:0", text: "Found it." },
  ]);
});

test("thinking still arriving has no duration, and the working line says so", () => {
  const items = turnStreamItems(RUNNING, journal([{ kind: "thought_delta", text: "Hm", at: 1000 }, { kind: "thought_delta", text: "m", at: 2000 }]));
  assert.deepEqual(reply(items), [
    { kind: "thought", id: "turn:1", text: "Hmm", attachments: [], isStreaming: true },
    { kind: "working", id: "turn:working", phase: { kind: "working", word: "Thinking" }, activity: "thinking" },
  ]);
});

test("a block inside a thought is listed with it, and a block in a message is a row of its own", () => {
  const items = reply(
    turnStreamItems(
      TURN,
      journal([
        { kind: "thought_delta", text: "Look at this." },
        { kind: "thought_content", data: { block: { type: "image", mime_type: "image/png", encoded_bytes: 4 } } },
        { kind: "message_content", data: { block: { type: "resource_link", uri: "file:///project/report.md", name: "report.md" } } },
        { kind: "message_content", data: { block: { type: "unhandled", kind: "video_clip" } } },
      ]),
    ),
  );
  assert.deepEqual(items[0].kind === "thought" && items[0].attachments, [{ icon: "image", label: "Image", detail: "image/png" }]);
  assert.deepEqual(items.slice(1), [
    { kind: "file", id: "turn:3", name: "report.md", path: "/project/report.md" },
    { kind: "attachment", id: "turn:4", attachment: { icon: "question", label: "Video clip", detail: "" } },
  ]);
});

const LINKS: readonly (readonly [string, Record<string, unknown>, StreamItem])[] = [
  ["a file with spaces in its name", { uri: "file:///projects/atlas/docs/login%20flow.md" }, { kind: "file", id: "turn:1", name: "login flow.md", path: "/projects/atlas/docs/login flow.md" }],
  ["a file named by its title", { uri: "file:///projects/atlas/out.csv", title: "Export", name: "out.csv" }, { kind: "file", id: "turn:1", name: "Export", path: "/projects/atlas/out.csv" }],
  ["a page on another site", { uri: "https://example.org/report", name: "Report" }, { kind: "attachment", id: "turn:1", attachment: { icon: "file", label: "Report", detail: "https://example.org/report" } }],
  ["a file on another host", { uri: "file://server/share/report.md", name: "report.md" }, { kind: "attachment", id: "turn:1", attachment: { icon: "file", label: "report.md", detail: "file://server/share/report.md" } }],
  ["a file address that does not decode", { uri: "file:///projects/atlas/%E0%A4%A.md", name: "broken.md" }, { kind: "attachment", id: "turn:1", attachment: { icon: "file", label: "broken.md", detail: "file:///projects/atlas/%E0%A4%A.md" } }],
];

for (const [name, block, expected] of LINKS) {
  test(`a link in a message to ${name} is shown as ${expected.kind === "file" ? "a file row" : "a plain row"}`, () => {
    const items = reply(turnStreamItems(TURN, journal([{ kind: "message_content", data: { block: { type: "resource_link", ...block } } }])));
    assert.deepEqual(items, [expected]);
  });
}

test("a tool row opens to the output its call reported", () => {
  const [row] = reply(
    turnStreamItems(
      RUNNING,
      journal([
        { kind: "tool_start", data: { id: "a", name: "`cargo test login`", kind: "execute", tool: "bash", status: "pending" }, at: 1000 },
        { kind: "tool_end", data: { id: "a", status: "completed", content: [{ type: "text", text: "running 14 tests\ntest result: ok" }] }, at: 4400 },
      ]),
    ),
  );
  assert.deepEqual(row, {
    kind: "action",
    id: "turn:1",
    icon: "terminal",
    verb: "Run",
    target: "cargo test login",
    status: "done",
    durationMs: 3400,
    detail: { command: "cargo test login", content: [{ kind: "text", text: "running 14 tests\ntest result: ok" }], locations: [], isTruncated: false },
  });
});

test("an edit carries its diff, and a later update replaces the content before it", () => {
  const [row] = reply(
    turnStreamItems(
      RUNNING,
      journal([
        { kind: "tool_start", data: { id: "a", name: "Edit src/auth/session.rs", kind: "edit", content: [{ type: "text", text: "Preparing" }] } },
        {
          kind: "tool_end",
          data: {
            id: "a",
            status: "completed",
            content: [{ type: "diff", path: "src/auth/session.rs", old_text: "start();\nexpire();\n", new_text: "start();\nrefresh();\nexpire();\n" }],
            locations: [{ path: "src/auth/session.rs", line: 2 }],
            truncated: true,
          },
        },
      ]),
    ),
  );
  assert.equal(row.kind === "action" && row.verb, "Edit");
  assert.equal(row.kind === "action" && row.target, "src/auth/session.rs");
  assert.deepEqual(row.kind === "action" && row.detail, {
    content: [
      {
        kind: "diff",
        path: "src/auth/session.rs",
        rows: [
          { tone: "context", text: "start();" },
          { tone: "add", text: "refresh();" },
          { tone: "context", text: "expire();" },
        ],
        added: 1,
        removed: 0,
      },
    ],
    locations: [{ path: "src/auth/session.rs", line: 2 }],
    isTruncated: true,
  });
});

test("tool content the journal holds by reference is named, never invented", () => {
  const [row] = reply(
    turnStreamItems(
      TURN,
      journal([
        {
          kind: "tool_end",
          data: {
            id: "a",
            name: "Run the suite",
            kind: "execute",
            status: "failed",
            content: [
              { type: "terminal", terminal_id: "term-1" },
              { type: "resource_link", uri: "https://example.org/log", title: "Build log" },
              { type: "resource", uri: "file:///a", text: "body" },
              { type: "session", session_id: "child" },
              { type: "diff", path: "", old_text: "", new_text: "" },
            ],
          },
        },
      ]),
    ),
  );
  assert.equal(row.kind === "action" && row.status, "failed");
  assert.deepEqual(row.kind === "action" && row.detail?.content, [
    { kind: "terminal", terminalId: "term-1" },
    { kind: "attachment", attachment: { icon: "file", label: "Build log", detail: "https://example.org/log" } },
    { kind: "attachment", attachment: { icon: "file", label: "file:///a", detail: "" } },
    { kind: "text", text: "body" },
    { kind: "attachment", attachment: { icon: "comment", label: "Helper session", detail: "child" } },
  ]);
});

test("a call with nothing reported has nothing to open, and one location is its target", () => {
  const [row] = reply(turnStreamItems(TURN, journal([{ kind: "tool_end", data: { id: "a", name: "Read", kind: "read", locations: [{ path: "src/main.rs" }] } }])));
  assert.deepEqual(row, { kind: "action", id: "turn:1", icon: "file", verb: "Read", target: "src/main.rs", status: "done" });
});

const HINTED_TOOL_CASES: readonly { name: string | undefined; hints: { kind?: string; tool?: string; path?: string }; expected: ReturnType<typeof describeTool> }[] = [
  { name: "Write file", hints: { kind: "edit", tool: "write" }, expected: { kind: "action", icon: "edit", verb: "Write", target: "file" } },
  { name: "Summon familiar", hints: { kind: "think" }, expected: { kind: "action", icon: "spark", verb: "Think", target: "Summon familiar" } },
  { name: "Tidy imports", hints: { kind: "edit", path: "src/app.ts" }, expected: { kind: "action", icon: "edit", verb: "Edit", target: "src/app.ts" } },
  { name: "Summon familiar", hints: { kind: "other" }, expected: { kind: "action", icon: "wrench", verb: "Summon familiar", target: "" } },
  { name: "Search issues", hints: { tool: "mcp__github__search_issues" }, expected: { kind: "connector", server: "github", tool: "Search issues" } },
  { name: undefined, hints: { kind: "fetch", path: "notes.md" }, expected: { kind: "action", icon: "globe", verb: "Fetch", target: "notes.md" } },
];

for (const { name, hints, expected } of HINTED_TOOL_CASES) {
  test(`describeTool reads ${JSON.stringify(name)} with ${JSON.stringify(hints)}`, () => {
    assert.deepEqual(describeTool(name, undefined, hints), expected);
  });
}

test("a plan entry keeps the priority its agent gave it", () => {
  const [plan] = reply(turnStreamItems(RUNNING, journal([{ kind: "agent_plan", data: { entries: [{ content: "Fix", status: "pending", priority: "high" }, { content: "Tidy", status: "pending", priority: "urgent" }] } }])));
  assert.deepEqual(plan.kind === "plan" && plan.steps, [
    { label: "Fix", status: "pending", priority: "high" },
    { label: "Tidy", status: "pending" },
  ]);
});

test("a named plan updates in place, as a checklist or as written text, and can be removed", () => {
  const rows = [
    { kind: "agent_plan_update", data: { plan_id: "p1", format: "items", entries: [{ content: "Read", status: "pending" }], truncated: false } },
    { kind: "agent_plan_update", data: { plan_id: "p2", format: "markdown", path: "plans/retry.md", content: "# Retry\n\nTwice." } },
    { kind: "agent_plan_update", data: { plan_id: "p1", format: "items", entries: [{ content: "Read", status: "completed" }], truncated: false } },
  ];
  assert.deepEqual(reply(turnStreamItems(TURN, journal(rows))), [
    { kind: "plan", id: "turn:1", steps: [{ label: "Read", status: "done" }], hasMoreSteps: false },
    { kind: "plan-text", id: "turn:2", text: "# Retry\n\nTwice.", path: "plans/retry.md" },
  ]);
  const removed = reply(turnStreamItems(TURN, journal([...rows, { kind: "agent_plan_removed", data: { plan_id: "p2" } }])));
  assert.deepEqual(removed[1], { kind: "note", id: "turn:2", tone: "muted", text: "Plan removed" });
});

const HELPER_CASES: readonly { state: string | undefined; isActive: boolean; expected: string }[] = [
  { state: "running", isActive: true, expected: "working" },
  { state: "running", isActive: false, expected: "idle" },
  { state: "completed", isActive: true, expected: "done" },
  { state: "failed", isActive: false, expected: "failed" },
  { state: "cancelled", isActive: true, expected: "idle" },
  { state: "a state this build does not know", isActive: true, expected: "idle" },
  { state: undefined, isActive: true, expected: "idle" },
];

for (const { state, isActive, expected } of HELPER_CASES) {
  test(`a helper reported as ${JSON.stringify(state)} in ${isActive ? "a running" : "a settled"} turn is ${expected}`, () => {
    assert.equal(helperState(state, isActive), expected);
  });
}

test("a helper is one row that follows the state its agent reports", () => {
  const items = reply(
    turnStreamItems(
      RUNNING,
      journal([
        { kind: "subagent", data: { session_id: "child", title: "Scout", description: "Find tests that assume the old order", state: "running" } },
        { kind: "text_delta", text: "Waiting on Scout." },
        { kind: "subagent", data: { session_id: "child", state: "completed", stop_reason: "end_turn" } },
      ]),
    ),
  );
  assert.deepEqual(items[0], { kind: "helper", id: "turn:1", name: "Scout", task: "Find tests that assume the old order", state: "done" });
  assert.deepEqual(kinds(items), ["helper", "text", "working"]);
});

test("a notice is one row with its severity, title and description", () => {
  const items = reply(turnStreamItems(TURN, journal([{ kind: "notice", data: { severity: "warning", title: "Rate limited", description: "Retrying in 20 seconds" } }, { kind: "notice", data: { severity: "loud", title: "Heads up" } }])));
  assert.deepEqual(items, [
    { kind: "notice", id: "turn:1", severity: "warning", title: "Rate limited", description: "Retrying in 20 seconds" },
    { kind: "notice", id: "turn:2", severity: "info", title: "Heads up", description: "" },
  ]);
});

test("a compaction is one row that follows its status and keeps its summary", () => {
  const started = [{ kind: "compaction", data: { id: "c1", status: "in_progress" } }];
  const running = turnStreamItems(RUNNING, journal(started));
  assert.deepEqual(reply(running), [
    { kind: "compaction", id: "turn:1", status: "running", summary: "" },
    { kind: "working", id: "turn:working", phase: { kind: "compacting" }, activity: "reading" },
  ]);
  const finished = turnStreamItems(
    RUNNING,
    journal([...started, { kind: "compaction_summary_delta", text: "Kept the login ", data: { id: "c1" } }, { kind: "compaction_summary_delta", text: "fix.", data: { id: "c1" } }, { kind: "compaction", data: { id: "c1", status: "completed" } }]),
  );
  assert.deepEqual(reply(finished), [
    { kind: "compaction", id: "turn:1", status: "done", summary: "Kept the login fix." },
    { kind: "working", id: "turn:working", phase: { kind: "working", word: "Working" }, activity: "thinking" },
  ]);
  const failed = reply(turnStreamItems(TURN, journal([{ kind: "compaction", data: { id: "c2", status: "failed", error: "Out of room", summary: [{ type: "text", text: "Partial." }] } }])));
  assert.deepEqual(failed, [{ kind: "compaction", id: "turn:1", status: "failed", summary: "Partial.", error: "Out of room" }]);
});

test("two compactions that carry no id are two rows, each keeping its own summary", () => {
  const rows = journal([
    { kind: "compaction", data: { status: "in_progress" } },
    { kind: "compaction_summary_delta", text: "First." },
    { kind: "compaction", data: { status: "completed" } },
    { kind: "compaction", data: { status: "in_progress" } },
    { kind: "compaction_summary_delta", text: "Second." },
    { kind: "compaction", data: { status: "completed" } },
  ]);
  assert.deepEqual(reply(turnStreamItems(TURN, rows)), [
    { kind: "compaction", id: "turn:1", status: "done", summary: "First." },
    { kind: "compaction", id: "turn:4", status: "done", summary: "Second." },
  ]);
});

test("a compaction with no id that reports progress twice is still one row", () => {
  const rows = journal([{ kind: "compaction", data: { status: "in_progress" } }, { kind: "compaction", data: { status: "in_progress" } }, { kind: "compaction", data: { status: "completed" } }]);
  assert.deepEqual(kinds(reply(turnStreamItems(TURN, rows))), ["compaction"]);
});

test("the ACP stream keeps one copy of every row across a reconnect and names unrecognized updates", async () => {
  const events = journal([
    { kind: "user_delta", text: "echo" },
    { kind: "thought_delta", text: "checking" },
    { kind: "tool_start", data: { id: "call", name: "Read" } },
    { kind: "tool_end", data: { id: "call", status: "completed" } },
    { kind: "agent_plan", data: { entries: [{ content: "First" }] } },
    { kind: "agent_plan_update", data: { plan_id: "p", entries: [{ content: "Next" }] } },
    { kind: "agent_plan_removed", data: { plan_id: "p" } },
    { kind: "available_commands", data: { commands: [] } },
    { kind: "current_mode", data: { mode_id: "plan" } },
    { kind: "acp_config_options", data: { options: [] } },
    { kind: "session_info", data: { title: "Session" } },
    { kind: "context_usage", data: { used: 1, size: 100 } },
    { kind: "notice", data: { title: "Working" } },
    { kind: "compaction", data: { id: "c", status: "in_progress" } },
    { kind: "compaction_summary_delta", text: "Summary", data: { id: "c" } },
    { kind: "subagent", data: { session_id: "child", title: "Helper" } },
    { kind: "session_message", data: { message_id: "m" } },
    { kind: "session_message_delta", data: { message_id: "m" }, text: "Follow-up" },
    { kind: "unhandled_update", data: { kind: "tool_call", parsed: false } },
    { kind: "unhandled_update", data: { kind: "future_update", parsed: false } },
    { kind: "text_delta", text: "Answer" },
  ]);
  const first = await readTurnBatch(TURN.id, 0, async () => events.slice(0, 14));
  await assert.rejects(readTurnBatch(TURN.id, first.cursor, async () => events.slice(13)), /sequence mismatch/);
  const rest = await readTurnBatch(TURN.id, first.cursor, async (cursor) => events.slice(cursor));

  const items = reply(turnStreamItems(TURN, [...first.events, ...rest.events]));
  assert.deepEqual(items, reply(turnStreamItems(TURN, events)));
  assert.deepEqual(kinds(items), ["thought", "action", "plan", "note", "note", "notice", "compaction", "helper", "unknown", "unknown", "unknown", "unknown", "text"]);
  assert.deepEqual(items.filter(item => item.kind === "unknown").map(item => item.eventKind),
    ["session_message", "session_message_delta", "tool_call", "future_update"]);
  assert.equal(items.find(item => item.kind === "compaction")?.summary, "Summary");
});

test("a mode change is one plain row", () => {
  assert.deepEqual(reply(turnStreamItems(TURN, journal([{ kind: "current_mode", data: { mode_id: "plan_mode" } }]))), [{ kind: "note", id: "turn:1", tone: "muted", text: "Mode: Plan mode" }]);
});

test("an update the engine could not project is a visible row naming that update", () => {
  const items = reply(turnStreamItems(TURN, journal([{ kind: "unhandled_update", data: { kind: "elicitation_request", parsed: false } }, { kind: "unhandled_update", data: { kind: "elicitation_request", parsed: true } }, { kind: "unhandled_update", data: { kind: null } }])));
  assert.deepEqual(items, [
    { kind: "unknown", id: "turn:1", eventKind: "elicitation_request", count: 2, text: "" },
    { kind: "unknown", id: "turn:3", eventKind: "unhandled_update", count: 1, text: "" },
  ]);
});

test("session details, the owner's echoed words and the command list add no rows", () => {
  const silent = ["session_info", "available_commands", "user_delta", "user_content"].map((kind) => ({ kind, text: "echo" }));
  assert.deepEqual(kinds(reply(turnStreamItems(TURN, journal([...silent, { kind: "message", text: "Done." }])))), ["text"]);
});

test("the slash menu reads the newest command list a journal holds", () => {
  const rows = journal([
    { kind: "available_commands", data: { commands: [{ name: "old" }] } },
    { kind: "text_delta", text: "Hi" },
    { kind: "available_commands", data: { commands: [{ name: "review", description: "Check the current changes", input_hint: "path" }, { name: "compact" }, { description: "no name" }] } },
  ]);
  assert.deepEqual(reportedCommands(rows), [
    { name: "review", description: "Check the current changes", inputHint: "path" },
    { name: "compact", description: "", inputHint: "" },
  ]);
  assert.equal(reportedCommands(journal([{ kind: "text_delta", text: "Hi" }])), null);
});
