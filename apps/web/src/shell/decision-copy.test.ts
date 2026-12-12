import test from "node:test";
import assert from "node:assert/strict";
import { readDecisionModel } from "../decision-model-api.ts";
import type { Decision } from "../decision-queue.ts";
import SETTINGS from "../gallery/decision-model.json" with { type: "json" };
import type { Chat, TaskRecord } from "../workspace-api";
import type { CrewSources } from "./crew-model.ts";
import { askedLine, speakerOf, summarizeDecision, waitingLine } from "./decision-copy.ts";

const chat = (id: string, title: string): Chat => ({ id, title, kind: "codex", cwd: "/projects/atlas", created_at_ms: 0, updated_at_ms: 0, turns: [] });
const SOURCES: CrewSources = {
  chats: [chat("ceo-chat", "Goblin CEO"), chat("pip", "Login tests")],
  tasks: [],
  projects: [{ id: "atlas", name: "Atlas", cwd: "/projects/atlas", created_at_ms: 0 }],
  ceo: { project_id: "atlas", chat_id: "ceo-chat" },
  waitingChatIds: [],
  isFresh: true,
  nowMs: 0,
};

const permission = (chatId: string): Decision => ({
  kind: "permission",
  id: "permission",
  createdAtMs: 0,
  permission: { id: "p", chat_id: chatId, turn_id: "turn", title: "Run scoped tests", tool_kind: "execute", command: null, folder: "/projects/atlas", paths: [], paths_unknown: false, changes: [], is_whole: true, has_hidden_characters: false, is_outside_sandbox: false, raw_input: "{}", can_allow_in_chat: true, options: [], created_at_ms: 0 },
});
const question = (projectId: string): Decision => ({
  kind: "question",
  id: "question",
  createdAtMs: 0,
  question: { id: "q", project_id: projectId, prompt: "Which first?", choices: [], recommended: null, answer: null, created_at_ms: 0 },
});
const plan = (chatId: string): Decision => ({
  kind: "plan",
  id: "plan",
  createdAtMs: 0,
  proposal: { id: "p", chat_id: chatId, created_at_ms: 0, plan_id: "plan", title: "Checkout hardening", node_count: 2, project_ids: ["atlas"], state: "pending" },
});
const landing = (need: "uncertain" | "awaiting_owner" | "failed" | "possible_merge", taskId = "search", title = "Search ranking"): Decision => ({
  kind: "landing",
  id: "landing:land-search",
  landing: {
    projectId: "atlas",
    need,
    readFailure: null,
    entry: { id: "land-search", position: 6, task_id: taskId, title, state: "uncertain", lander: "ceo", head: null, reason: null, note: null, deadline_ms: null, pull_request_url: null, checks: "pending" },
  },
});
const SEARCH_QUEST: TaskRecord = {
  id: "search",
  project_id: "atlas",
  title: "Search ranking",
  state: "ready",
  worktree: null,
  worktree_project_id: "task-search",
  steps: [{ id: "review", kind: "review", state: "completed", chat_id: null }],
  repairs_used: 0,
  repairs_by_signature: {},
  freshness_restarts: 0,
  cleanup: "retained",
  created_at_ms: 0,
  updated_at_ms: 0,
};
const budget = (taskId: string): Decision => ({
  kind: "budget",
  id: `budget:budget-${taskId}`,
  createdAtMs: 0,
  card: { kind: "budget_spent", id: `budget-${taskId}`, task_id: taskId, project_id: "atlas", title: "Search ranking", repairs: 2, why: "Its checking allows 2 automatic repairs and all of them are used.", created_at_ms: 0 },
});
const approval: Decision = {
  kind: "approval",
  id: "approval",
  createdAtMs: 0,
  approval: { operation_id: "op", project_id: "atlas", server_id: "browser-tools", tool: "browser_navigate", state: "awaiting_approval", arguments: {}, created_at_ms: 0 },
};
const modelChange: Decision = {
  kind: "decision-model",
  id: "decision-model:card",
  createdAtMs: 0,
  card: { id: "card", at_ms: 0, digest: "d".repeat(64), text: "The CEO proposes that the decision model send briefs from Atlas.", changes: { project_ids: ["atlas"] } },
  model: readDecisionModel(SETTINGS),
};

const CASES: readonly { name: string; decision: Decision; expected: ReturnType<typeof summarizeDecision> }[] = [
  { name: "a goblin's permission request names its session", decision: permission("pip"), expected: { persona: "general", title: "Login tests", detail: "Asks to run a tool" } },
  { name: "the CEO's permission request wears the CEO", decision: permission("ceo-chat"), expected: { persona: "ceo", title: "Goblin CEO", detail: "Asks to run a tool" } },
  { name: "a permission request from an unknown session uses the neutral goblin", decision: permission("gone"), expected: { persona: "general", title: "Goblin", detail: "Asks to run a tool" } },
  { name: "a question is named for its project", decision: question("atlas"), expected: { persona: "general", title: "Atlas", detail: "Needs your call" } },
  { name: "a question for an unregistered project shows the project ID", decision: question("studio"), expected: { persona: "general", title: "studio", detail: "Needs your call" } },
  { name: "a tool approval is named for its project", decision: approval, expected: { persona: "general", title: "Atlas", detail: "Asks to run a tool" } },
  { name: "a plan from the CEO wears the CEO", decision: plan("ceo-chat"), expected: { persona: "ceo", title: "Checkout hardening", detail: "Proposes a plan" } },
  { name: "a decision model proposal wears the CEO", decision: modelChange, expected: { persona: "ceo", title: "CEO", detail: "Proposes a decision model change" } },
  { name: "an uncertain landing names its quest and asks for an inspection", decision: landing("uncertain"), expected: { persona: "general", title: "Search ranking", detail: "Landing to inspect" } },
  { name: "a parked landing asks for the owner's approval", decision: landing("awaiting_owner"), expected: { persona: "general", title: "Search ranking", detail: "Waits for your approval" } },
  { name: "a failed landing says it did not land", decision: landing("failed"), expected: { persona: "general", title: "Search ranking", detail: "Did not land" } },
  { name: "a quest whose repairs are used up wears its quest's goblin and says so", decision: budget("search"), expected: { persona: "general", title: "Search ranking", detail: "Its repairs are used up" } },
  { name: "a quest that is gone is still named from its card", decision: budget("gone"), expected: { persona: "general", title: "Search ranking", detail: "Its repairs are used up" } },
  { name: "a removal that may have merged says so", decision: landing("possible_merge"), expected: { persona: "general", title: "Search ranking", detail: "May have merged" } },
];

for (const { name, decision, expected } of CASES) {
  test(name, () => {
    assert.deepEqual(summarizeDecision(decision, SOURCES), expected);
  });
}

const ASKED_CASES: readonly (readonly [string, Decision, string])[] = [
  ["a question by its first line", question("atlas"), "Which first?"],
  ["a permission request by what it would run", permission("pip"), "Run Run scoped tests"],
  ["a tool approval by its tool", approval, "Browser navigate"],
  ["a plan by its title", plan("ceo-chat"), "Plan: Checkout hardening"],
  ["a decision model proposal by what it is, never its text", modelChange, "Decision model change"],
  ["a landing by its quest", landing("failed"), "Landing: Search ranking"],
  ["a quest whose repairs are used up by its title", budget("search"), "Repairs used up: Search ranking"],
];

for (const [name, decision, expected] of ASKED_CASES) {
  test(`the CEO's log names ${name}`, () => {
    assert.equal(askedLine(decision), expected);
  });
}

const WAITING_CASES: readonly (readonly [string, readonly Decision[], ReturnType<typeof waitingLine>])[] = [
  ["nothing waits", [], null],
  ["one card says what it asks and where it waits", [question("atlas")], { text: "Which first?", note: "Waits in the Command Center" }],
  ["two cards are counted", [question("atlas"), permission("pip")], { text: "2 cards wait in the Command Center" }],
  ["three cards are counted", [question("atlas"), permission("pip"), plan("ceo-chat")], { text: "3 cards wait in the Command Center" }],
];

for (const [name, queue, expected] of WAITING_CASES) {
  test(`the CEO's one waiting line when ${name}`, () => {
    assert.deepEqual(waitingLine(queue), expected);
  });
}

test("a landing card wears the goblin of its quest's current stage", () => {
  const summary = summarizeDecision(landing("failed"), { ...SOURCES, tasks: [SEARCH_QUEST] });
  assert.equal(summary.persona, "reviewer");
});

test("a landing whose title has no visible character is named by its quest id in the alert and the CEO's line", () => {
  const invisible = landing("failed", "search", "\u200b\u3164");
  assert.equal(summarizeDecision(invisible, SOURCES).title, "search");
  assert.equal(askedLine(invisible), "Landing: search");
});

test("the words on a card are said to be the CEO's or the goblin's that wrote them", () => {
  const named: CrewSources = { ...SOURCES, chats: [...SOURCES.chats, { ...chat("brix", "Docs"), name: "Brix" }] };

  assert.deepEqual(speakerOf({ role: "ceo", chat_id: "ceo-chat" }, named), { persona: "ceo", name: "CEO" });
  assert.equal(speakerOf({ role: "goblin", chat_id: "brix" }, named).name, "Brix");
  assert.deepEqual(speakerOf({ role: "goblin", chat_id: "gone" }, named), { persona: "general", name: "Goblin" });
});

test("the CEO's one waiting line for a lone key card never repeats what the key is for", () => {
  const key: Decision = {
    kind: "key",
    id: "key:key-hero",
    createdAtMs: 0,
    card: { kind: "key", id: "key-hero", project_id: "atlas", asked_by: { role: "ceo", chat_id: "ceo-chat" }, need: { kind: "provider_key", provider: "openrouter", provider_name: "OpenRouter" }, receives: "Every agent signed in with OpenRouter receives it, in every project", why: "Make the hero image", created_at_ms: 0 },
  };

  assert.deepEqual(waitingLine([key]), { text: "Add a key", note: "Waits in the Command Center" });
  assert.deepEqual(summarizeDecision(key, SOURCES), { persona: "ceo", title: "CEO", detail: "Needs a key" });
});

test("a sign-in card wears the neutral goblin and the agent's name", () => {
  const decision: Decision = { kind: "sign-in", id: "sign-in:x", createdAtMs: 0, card: { kind: "sign_in", id: "x", agent_id: "pi", agent_name: "Pi", account: "default", cause: "not_signed_in", created_at_ms: 0 } };
  assert.deepEqual(summarizeDecision(decision, SOURCES), { persona: "general", title: "Pi", detail: "Needs a sign-in" });
  assert.equal(askedLine(decision), "Sign in Pi");
});
