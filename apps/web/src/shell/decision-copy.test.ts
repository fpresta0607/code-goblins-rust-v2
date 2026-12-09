import test from "node:test";
import assert from "node:assert/strict";
import { readDecisionModel } from "../decision-model-api.ts";
import type { Decision } from "../decision-queue.ts";
import SETTINGS from "../gallery/decision-model.json" with { type: "json" };
import type { Chat } from "../workspace-api";
import type { CrewSources } from "./crew-model.ts";
import { askedLine, summarizeDecision, waitingLine } from "./decision-copy.ts";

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
  permission: { id: "p", chat_id: chatId, turn_id: "turn", title: "Run scoped tests", tool_kind: "execute", options: [], created_at_ms: 0, expires_at_ms: 1 },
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
