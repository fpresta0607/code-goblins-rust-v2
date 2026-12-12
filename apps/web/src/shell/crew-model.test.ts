import test from "node:test";
import assert from "node:assert/strict";
import { buildCrew, ceoState, chatState, crewLabel, crewSquares, memberForChat, mentionGoblins, nameOrRole, personaForRole, questMember, questState, RECENT_WINDOW_MS, type CrewSources } from "./crew-model.ts";
import type { Chat, ChatTurn, Project, TaskRecord } from "../workspace-api";
import type { SquareFace } from "./shows-model.ts";

const NOW = 10 * RECENT_WINDOW_MS;
const ATLAS: Project = { id: "atlas", name: "Atlas", cwd: "/projects/atlas", created_at_ms: 0 };

const turn = (state: string): ChatTurn => ({ id: `turn-${state}`, session_id: "session", state, text: "", created_at_ms: 0, updated_at_ms: 0 });
const chat = (id: string, parts: Partial<Chat> = {}): Chat => ({ id, title: id, kind: "codex", cwd: ATLAS.cwd, created_at_ms: 0, updated_at_ms: NOW, turns: [], ...parts });
const task = (id: string, parts: Partial<TaskRecord> = {}): TaskRecord => ({
  id,
  project_id: "atlas",
  title: id,
  state: "implementing",
  worktree: null,
  worktree_project_id: "atlas-worktree",
  steps: [],
  repairs_used: 0,
  repairs_by_signature: {},
  freshness_restarts: 0,
  cleanup: "retained",
  created_at_ms: 0,
  updated_at_ms: 0,
  ...parts,
});
const sources = (parts: Partial<CrewSources> = {}): CrewSources => ({ chats: [], tasks: [], projects: [ATLAS], ceo: null, waitingChatIds: [], isFresh: true, nowMs: NOW, ...parts });

const CHAT_STATE_CASES: readonly { name: string; turns: ChatTurn[]; isFresh?: boolean; isWaiting?: boolean; expected: string }[] = [
  { name: "a running turn", turns: [turn("running")], expected: "working" },
  { name: "a turn that is stopping", turns: [turn("cancelling")], expected: "working" },
  { name: "a queued turn, which has not started", turns: [turn("queued")], expected: "idle" },
  { name: "an uncertain turn, which needs the owner", turns: [turn("uncertain")], expected: "waiting" },
  { name: "a failed last turn", turns: [turn("failed")], expected: "failed" },
  { name: "a completed last turn", turns: [turn("completed")], expected: "done" },
  { name: "a cancelled last turn", turns: [turn("cancelled")], expected: "idle" },
  { name: "no turns yet", turns: [], expected: "idle" },
  { name: "a running turn with a permission request waiting", turns: [turn("running")], isWaiting: true, expected: "waiting" },
  { name: "a running turn seen through stale data", turns: [turn("running")], isFresh: false, expected: "idle" },
];

for (const { name, turns, isFresh = true, isWaiting = false, expected } of CHAT_STATE_CASES) {
  test(`${name} shows as ${expected}`, () => {
    assert.equal(chatState(chat("pip", { turns }), isFresh, isWaiting), expected);
  });
}

const QUEST_STATE_CASES: readonly (readonly [string, string])[] = [
  ["preparing", "working"],
  ["verifying", "working"],
  ["cancelling", "working"],
  ["ready", "done"],
  ["needs_attention", "failed"],
  ["uncertain", "waiting"],
];

for (const [state, expected] of QUEST_STATE_CASES) {
  test(`a ${state} quest shows as ${expected}`, () => {
    assert.equal(questState({ state }, null, true), expected);
  });
}

const HELD = "held before its next step: its edits in src/auth/session.rs meet those of Login timeout fix";

for (const [state] of QUEST_STATE_CASES) {
  test(`a ${state} quest the engine holds before its next step shows as waiting`, () => {
    assert.equal(questState({ state, waiting_reason: HELD }, "done", true), "waiting");
  });
}

test("a quest that waits for something other than a hold keeps its state, and a stale hold never looks waiting", () => {
  assert.equal(questState({ state: "implementing", waiting_reason: "Waiting for 2 GiB of available capacity." }, null, true), "working");
  assert.equal(questState({ state: "needs_attention", waiting_reason: `not ${HELD}` }, null, true), "failed");
  assert.equal(questState({ state: "implementing", waiting_reason: HELD }, null, false), "idle");
});

test("a quest waits when its goblin waits, and stale data never looks busy", () => {
  assert.equal(questState({ state: "implementing" }, "waiting", true), "waiting");
  assert.equal(questState({ state: "implementing" }, "working", false), "idle");
});

test("an unknown role uses the neutral goblin", () => {
  assert.equal(personaForRole("neutral"), "general");
  assert.equal(personaForRole("reviewer"), "reviewer");
});

test("a quest row is named for the quest, opens its latest goblin by its name and wears the goblin of the stage it runs next", () => {
  const quest = task("Login tests", {
    steps: [
      { id: "plan", kind: "plan", state: "completed", chat_id: "planner" },
      { id: "build", kind: "implement", state: "running", chat_id: "pip" },
      { id: "review", kind: "review", state: "pending" },
    ],
  });
  const member = questMember(quest, sources({ tasks: [quest], chats: [chat("planner", { name: "Iris" }), chat("pip", { name: "Pip", kind: "claude_code", turns: [turn("running")] })] }));
  assert.deepEqual(member, { id: "quest:Login tests", chatId: "pip", questId: "Login tests", persona: "reviewer", state: "working", title: "Login tests", goblinName: "Pip", roleName: "Reviewer", repository: "Atlas", harness: "claude_code" });
});

const NAMING_CASES: readonly { case: string; name: string | null | undefined; shown: string; label: string }[] = [
  { case: "a goblin with its generated name", name: "Moss", shown: "Moss", label: "Checkout review, Moss, Reviewer, Atlas" },
  { case: "a session that carries no name", name: null, shown: "Reviewer", label: "Checkout review, Reviewer, Atlas" },
  { case: "an older record without the field", name: undefined, shown: "Reviewer", label: "Checkout review, Reviewer, Atlas" },
];

for (const { case: description, name, shown, label } of NAMING_CASES) {
  test(`${description} shows ${shown} and keeps its role in its accessible name`, () => {
    const quest = task("Checkout review", { steps: [{ id: "review", kind: "review", state: "running", chat_id: "moss" }] });
    const [member] = buildCrew(sources({ tasks: [quest], chats: [chat("moss", { name, turns: [turn("running")] })] }));
    assert.equal(nameOrRole(member), shown);
    assert.equal(crewLabel(member), label);
  });
}

const NEXT_STAGE_CASES: readonly { name: string; steps: TaskRecord["steps"]; persona: string; roleName: string }[] = [
  { name: "no stage yet", steps: [], persona: "general", roleName: "Goblin" },
  { name: "a plan running", steps: [{ id: "plan", kind: "plan", state: "running", chat_id: "planner" }], persona: "planner", roleName: "Planner" },
  {
    name: "a build with no session yet",
    steps: [
      { id: "plan", kind: "plan", state: "completed", chat_id: "planner" },
      { id: "build", kind: "implement", state: "pending" },
    ],
    persona: "builder",
    roleName: "Builder",
  },
  {
    name: "checks the engine runs itself",
    steps: [
      { id: "build", kind: "implement", state: "completed", chat_id: "pip" },
      { id: "verify", kind: "verify", state: "queued", gate_id: "verify-1" },
    ],
    persona: "tester",
    roleName: "Tester",
  },
  { name: "a repair", steps: [{ id: "repair", kind: "repair", state: "pending" }], persona: "builder", roleName: "Builder" },
  { name: "a stage this build does not know", steps: [{ id: "deploy", kind: "deploy", state: "pending" }], persona: "general", roleName: "Goblin" },
];

for (const { name, steps, persona, roleName } of NEXT_STAGE_CASES) {
  test(`a quest with ${name} wears the ${persona} portrait`, () => {
    const member = questMember(task("quest", { steps }), sources({ chats: [chat("planner"), chat("pip")] }));
    assert.deepEqual([member.persona, member.roleName], [persona, roleName]);
  });
}

test("a quest with no goblin yet has nothing to open", () => {
  const [member] = buildCrew(sources({ tasks: [task("Queued quest", { state: "preparing" })] }));
  assert.equal(member.chatId, null);
  assert.equal(member.harness, null);
  assert.equal(member.persona, "general");
  assert.equal(member.state, "working");
});

test("cancelled and cleaned-up quests leave the crew", () => {
  assert.deepEqual(buildCrew(sources({ tasks: [task("a", { state: "cancelled" }), task("b", { cleanup: "removed" })] })), []);
});

test("the CEO is not a crew row", () => {
  assert.deepEqual(buildCrew(sources({ chats: [chat("ceo-chat", { turns: [turn("running")] })], ceo: { project_id: "atlas", chat_id: "ceo-chat" } })), []);
});

test("a goblin outside a quest stays while it is live or recent, then leaves", () => {
  const live = chat("live", { updated_at_ms: 0, turns: [turn("running")] });
  const recent = chat("recent", { updated_at_ms: NOW - RECENT_WINDOW_MS + 1, turns: [turn("completed")] });
  const old = chat("old", { updated_at_ms: NOW - RECENT_WINDOW_MS, turns: [turn("completed")] });
  assert.deepEqual(buildCrew(sources({ chats: [live, recent, old] })).map((member) => member.id), ["goblin:live", "goblin:recent"]);
});

test("a goblin outside a quest is named for its conversation and its repository only on an exact match", () => {
  const stray = chat("stray", { title: null, cwd: "/elsewhere", turns: [turn("running")] });
  const [member] = buildCrew(sources({ chats: [stray] }));
  assert.equal(member.questId, null);
  assert.equal(member.title, "Untitled");
  assert.equal(member.repository, null);
  assert.equal(member.goblinName, null);
  assert.equal(member.roleName, "Goblin");
});

test("a conversation bound as the CEO reads as the CEO, never by a name it held before", () => {
  const subject = sources({ chats: [chat("ceo-chat", { name: "Pip", turns: [turn("running")] })], ceo: { project_id: "atlas", chat_id: "ceo-chat" } });
  const member = memberForChat("ceo-chat", subject);
  assert.equal(member?.goblinName, null);
  assert.equal(member && nameOrRole(member), "CEO");
});

test("a goblin outside a quest carries the name the engine gave it", () => {
  const [member] = buildCrew(sources({ chats: [chat("stray", { name: "Fern", turns: [turn("running")] })] }));
  assert.equal(member.goblinName, "Fern");
  assert.equal(member.roleName, "Goblin");
});

test("the crew lists the newest first and keeps a stable order", () => {
  const crew = buildCrew(
    sources({
      tasks: [task("old quest", { created_at_ms: 1 }), task("new quest", { created_at_ms: 9 })],
      chats: [chat("b", { created_at_ms: 5, turns: [turn("running")] }), chat("a", { created_at_ms: 5, turns: [turn("running")] })],
    }),
  );
  assert.deepEqual(crew.map((member) => member.id), ["quest:new quest", "goblin:a", "goblin:b", "quest:old quest"]);
});

test("a permission request from a goblin marks only that goblin as waiting", () => {
  const crew = buildCrew(sources({ chats: [chat("pip", { turns: [turn("running")] }), chat("moss", { turns: [turn("running")] })], waitingChatIds: ["moss"] }));
  assert.deepEqual(crew.map((member) => [member.chatId, member.state]), [["moss", "waiting"], ["pip", "working"]]);
});

test("every session keeps its quest and its own portrait when the quest moves on", () => {
  const quest = task("Login tests", { steps: [{ id: "plan", kind: "plan", state: "completed", chat_id: "planner" }, { id: "build", kind: "implement", state: "running", chat_id: "pip" }] });
  const old = chat("planner", { updated_at_ms: 0, turns: [turn("completed")] });
  const subject = sources({ tasks: [quest], chats: [old, chat("pip")] });
  assert.equal(memberForChat("pip", subject)?.title, "Login tests");
  assert.equal(memberForChat("pip", subject)?.persona, "builder");
  const reviewNext = sources({ tasks: [{ ...quest, steps: [...quest.steps, { id: "review", kind: "review", state: "pending" }] }], chats: [old, chat("pip")] });
  assert.equal(memberForChat("pip", reviewNext)?.persona, "builder", "a conversation keeps its own goblin while its quest moves on");
  assert.equal(memberForChat("planner", subject)?.title, "Login tests");
  assert.equal(memberForChat("planner", subject)?.id, "goblin:planner");
  assert.equal(memberForChat("planner", subject)?.roleName, "Planner");
  assert.equal(memberForChat("gone", subject), null);
});

test("the goblins a message can mention are the named goblins in play, each with its quest and portrait", () => {
  const crew = buildCrew(
    sources({
      tasks: [
        task("Login tests", { created_at_ms: 3, steps: [{ id: "build", kind: "implement", state: "running", chat_id: "pip" }] }),
        task("Queued quest", { created_at_ms: 2, state: "preparing" }),
      ],
      chats: [
        chat("ceo-chat", { turns: [turn("running")] }),
        chat("pip", { name: "Pip", created_at_ms: 3, turns: [turn("running")] }),
        chat("fern", { name: "Fern", title: "Tidy the docs", created_at_ms: 1, turns: [turn("running")] }),
        chat("unnamed", { title: "Older session", turns: [turn("running")] }),
      ],
      ceo: { project_id: "atlas", chat_id: "ceo-chat" },
    }),
  );
  assert.deepEqual(mentionGoblins(crew), [
    { chatId: "pip", name: "Pip", quest: "Login tests", persona: "builder" },
    { chatId: "fern", name: "Fern", quest: "Tidy the docs", persona: "general" },
  ]);
});

const FACE: SquareFace = { kind: "picture", picture: { sha256: "a".repeat(64), width: 640, height: 400 } };
const squaresOf = (shown: CrewSources, faces: ReadonlyMap<string, SquareFace | null> = new Map()) => crewSquares(buildCrew(shown), shown.chats, faces);
const squareChats = (shown: CrewSources) => squaresOf(shown).map((square) => square.member.chatId);

test("the crew's squares run oldest first, so a goblin who joins takes the next square and none move", () => {
  const before = sources({ chats: [chat("pip", { created_at_ms: 1, turns: [turn("running")] }), chat("moss", { created_at_ms: 2, turns: [turn("running")] })] });
  const after = sources({ chats: [...before.chats, chat("fern", { created_at_ms: 3, turns: [turn("running")] })] });
  assert.deepEqual(squareChats(before), ["pip", "moss"]);
  assert.deepEqual(squareChats(after), ["pip", "moss", "fern"]);
});

test("a square keeps its place when its goblin's state changes", () => {
  const working = sources({ chats: [chat("pip", { created_at_ms: 1, turns: [turn("running")] }), chat("moss", { created_at_ms: 2, turns: [turn("running")] })] });
  assert.deepEqual(squareChats({ ...working, waitingChatIds: ["moss"] }), squareChats(working));
});

test("a square carries the face of the goblin's latest show and the step it reports for its running turn", () => {
  const running: ChatTurn = { ...turn("running"), id: "pip-turn" };
  const shown = sources({
    chats: [chat("pip", { created_at_ms: 1, turns: [running], activity: { turn_id: "pip-turn", label: "Running cargo test", reported_at_ms: 1 } }), chat("moss", { created_at_ms: 2, turns: [turn("running")] })],
  });
  const [pip, moss] = squaresOf(shown, new Map([["pip", FACE]]));
  assert.deepEqual({ face: pip.face, step: pip.step }, { face: FACE, step: "Running cargo test" });
  assert.deepEqual({ face: moss.face, step: moss.step }, { face: null, step: null });
});

test("one quest gives each session its own square in join order, even when a stage reuses a chat", () => {
  const quest = task("Login", {
    steps: [
      { id: "plan", kind: "plan", state: "completed", chat_id: "iris" },
      { id: "build", kind: "implement", state: "completed", chat_id: "pip" },
      { id: "repair", kind: "repair", state: "running", chat_id: "pip" },
    ],
  });
  const shown = sources({
    tasks: [quest],
    chats: [
      chat("pip", { created_at_ms: 3, turns: [turn("running")] }),
      chat("fern", { created_at_ms: 2 }),
      chat("iris", { created_at_ms: 1, updated_at_ms: 0, turns: [turn("completed")] }),
    ],
    waitingChatIds: ["pip"],
  });
  const squares = squaresOf(shown, new Map([["iris", FACE]]));
  assert.deepEqual(squares.map(({ member, face }) => [member.id, member.chatId, member.title, member.persona, member.state, face]), [
    ["goblin:iris", "iris", "Login", "planner", "done", FACE],
    ["goblin:fern", "fern", "fern", "general", "idle", null],
    ["goblin:pip", "pip", "Login", "builder", "waiting", null],
  ]);
  for (const { member } of squares) assert.deepEqual(memberForChat(member.chatId, shown), member);
});

test("an idle goblin outside a quest keeps its square until the sidebar window ends", () => {
  const idle = chat("fern", { updated_at_ms: NOW - RECENT_WINDOW_MS + 1 });
  assert.deepEqual(squareChats(sources({ chats: [idle] })), ["fern"]);
  assert.deepEqual(squareChats(sources({ chats: [idle], nowMs: NOW + 1 })), []);
});

test("the CEO and quests without a session never take a square", () => {
  const shown = sources({
    ceo: { project_id: "atlas", chat_id: "ceo" },
    chats: [chat("ceo", { turns: [turn("running")] })],
    tasks: [task("Queued"), task("Missing", { steps: [{ id: "build", kind: "implement", state: "running", chat_id: "gone" }] })],
  });
  assert.deepEqual(squaresOf(shown), []);
});

test("the CEO rests on idle after a reply and reports work and waiting", () => {
  assert.equal(ceoState(undefined, true, false), "idle");
  assert.equal(ceoState(chat("ceo", { turns: [turn("completed")] }), true, false), "idle");
  assert.equal(ceoState(chat("ceo", { turns: [turn("running")] }), true, false), "working");
  assert.equal(ceoState(chat("ceo", { turns: [turn("completed")] }), true, true), "waiting");
});
