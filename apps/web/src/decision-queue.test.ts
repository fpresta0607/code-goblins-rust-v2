import test from "node:test";
import assert from "node:assert/strict";
import { buildDecisionQueue, cardPosition, commandCenterCards, formatAge, permissionChoices, questionCopy, questionDecision, questionOptionId, type DecisionSources } from "./decision-queue.ts";
import { readDecisionModel } from "./decision-model-api.ts";
import SETTINGS from "./gallery/decision-model.json" with { type: "json" };
import type { LandingNeed } from "./shell/merge-train-model.ts";
import type { AcpPermission, Approval, OwnerQuestion, PortfolioProposalSummary } from "./workspace-api";

const NOW = 1_000_000;

const permission = (id: string, parts: Partial<AcpPermission> = {}): AcpPermission => ({
  id,
  chat_id: "chat",
  turn_id: "turn",
  title: "Run scoped tests",
  tool_kind: "execute",
  options: [
    { index: 0, kind: "allow_once", label: "Run tests" },
    { index: 1, kind: "reject_once", label: "Deny" },
  ],
  created_at_ms: NOW - 1000,
  expires_at_ms: NOW + 60_000,
  ...parts,
});
const question = (id: string, parts: Partial<OwnerQuestion> = {}): OwnerQuestion => ({
  id,
  project_id: "atlas",
  prompt: "Which first?",
  choices: ["Checks", "Review"],
  recommended: 0,
  answer: null,
  created_at_ms: NOW - 5000,
  ...parts,
});
const approval = (operation_id: string, parts: Partial<Approval> = {}): Approval => ({
  operation_id,
  project_id: "atlas",
  server_id: "browser-tools",
  tool: "browser_navigate",
  state: "awaiting_approval",
  arguments: {},
  created_at_ms: NOW - 3000,
  ...parts,
});
const proposal = (id: string, parts: Partial<PortfolioProposalSummary> = {}): PortfolioProposalSummary => ({
  id,
  chat_id: "ceo",
  created_at_ms: NOW - 4000,
  plan_id: `plan-${id}`,
  title: "Checkout hardening",
  node_count: 2,
  project_ids: ["atlas"],
  state: "pending",
  ...parts,
});
const sources = (parts: Partial<DecisionSources> = {}): DecisionSources => ({ permissions: [], questions: [], approvals: [], proposals: [], submittedPlanIds: [], modelProposals: [], landings: [], signIns: [], keys: [], elicitations: [], spends: [], budgets: [], unreadables: [], events: [], ...parts });
const ids = (parts: Partial<DecisionSources>) => buildDecisionQueue(sources(parts), NOW).map((decision) => decision.id);

test("nothing waiting is an empty queue", () => {
  assert.deepEqual(buildDecisionQueue(sources(), NOW), []);
});

test("permission requests come first, soonest deadline on top, then the rest oldest first", () => {
  assert.deepEqual(
    ids({
      permissions: [permission("late", { expires_at_ms: NOW + 90_000 }), permission("soon", { expires_at_ms: NOW + 10_000 })],
      questions: [question("oldest", { created_at_ms: NOW - 9000 })],
      approvals: [approval("newest", { created_at_ms: NOW - 1000 })],
      proposals: [proposal("middle", { created_at_ms: NOW - 4000 })],
    }),
    ["permission:chat:turn:soon", "permission:chat:turn:late", "question:atlas:oldest", "plan:middle", "approval:newest"],
  );
});

test("a decision model proposal waits among the rest by its age, with the settings it was read against", () => {
  const model = readDecisionModel(SETTINGS);
  const card = { id: "card-1", at_ms: NOW - 6000, digest: "d".repeat(64), text: "The CEO proposes.", changes: { project_ids: [] } };
  const queue = buildDecisionQueue(sources({ questions: [question("oldest", { created_at_ms: NOW - 9000 })], approvals: [approval("newest")], modelProposals: [{ card, model }] }), NOW);
  assert.deepEqual(
    queue.map((decision) => decision.id),
    ["question:atlas:oldest", "decision-model:card-1", "approval:newest"],
  );
  assert.deepEqual(queue[1], { kind: "decision-model", id: "decision-model:card-1", createdAtMs: NOW - 6000, card, model });
});

const landing = (id: string, need: LandingNeed["need"]): LandingNeed => ({
  projectId: "atlas",
  need,
  readFailure: null,
  entry: { id, position: 1, task_id: id, title: id, state: need === "possible_merge" ? "removed" : need, lander: "ceo", head: null, reason: null, note: null, deadline_ms: null, pull_request_url: null, checks: "pending" },
});

test("landings that need the owner wait after every timed card, in the order the train gives them", () => {
  assert.deepEqual(
    ids({
      landings: [landing("land-parked", "awaiting_owner"), landing("land-failed", "failed")],
      permissions: [permission("soon")],
      questions: [question("oldest")],
    }),
    ["permission:chat:turn:soon", "question:atlas:oldest", "landing:land-parked", "landing:land-failed"],
  );
});

test("a parked landing and its review are one decision with the same navigation target", () => {
  const review = { kind: "review", id: "review-search", entry_id: "land-search", project_id: "atlas", task_id: "search", title: "Search", head: "a".repeat(40), gate_id: "checks", sha256: "b".repeat(64), created_at_ms: NOW } as const;
  const queue = buildDecisionQueue(sources({ events: [review], landings: [landing("land-search", "awaiting_owner")] }), NOW);
  assert.deepEqual(queue, [{ kind: "event", card: review, id: "landing:land-search", createdAtMs: NOW }]);
});

test("an old shipped quest waits behind a new critical review and a failed landing", () => {
  const queue = ids({
    events: [
      { kind: "shipped", id: "notice-landed-old", task_id: "old", title: "Done", created_at_ms: 1 },
      { kind: "review", id: "review-new", entry_id: "new", project_id: "atlas", task_id: "search", title: "Search", head: "a".repeat(40), gate_id: "checks", sha256: "b".repeat(64), created_at_ms: NOW },
    ],
    landings: [landing("failed", "failed")],
  });
  assert.deepEqual(queue, ["landing:new", "landing:failed", "notice-landed-old"]);
});

test("budget cards, reviews and landings all wait before shipped notices", () => {
  const budget = { kind: "budget_spent" as const, id: "budget-fix", task_id: "fix", project_id: "atlas", title: "Fix the parser", repairs: 2, why: "Its checking allows 2 automatic repairs and all of them are used.", created_at_ms: NOW };
  const queue = ids({
    budgets: [budget],
    events: [
      { kind: "shipped", id: "notice-landed-old", task_id: "old", title: "Done", created_at_ms: 1 },
      { kind: "review", id: "review-new", entry_id: "new", project_id: "atlas", task_id: "search", title: "Search", head: "a".repeat(40), gate_id: "checks", sha256: "b".repeat(64), created_at_ms: NOW },
    ],
    landings: [landing("failed", "failed")],
  });
  assert.deepEqual(queue, ["budget:budget-fix", "landing:new", "landing:failed", "notice-landed-old"]);
});

test("a landing keeps its card id when its need changes", () => {
  assert.deepEqual(ids({ landings: [landing("land-search", "uncertain")] }), ids({ landings: [landing("land-search", "possible_merge")] }));
});

test("a pinned landing stays the card shown when its need changes and it moves", () => {
  const before = buildDecisionQueue(sources({ landings: [landing("land-parked", "awaiting_owner"), landing("land-search", "uncertain")] }), NOW);
  const pinnedId = before[1].id;
  const after = buildDecisionQueue(sources({ landings: [landing("land-search", "possible_merge"), landing("land-parked", "awaiting_owner")] }), NOW);
  const cards = commandCenterCards(after, [], pinnedId);
  const shown = cards[cardPosition(cards, pinnedId, 1)];
  assert.equal(shown.kind === "landing" && shown.landing.entry.id, "land-search");
  assert.equal(shown.kind === "landing" && shown.landing.need, "possible_merge");
});

test("cards of the same age keep a stable order", () => {
  const same = { created_at_ms: NOW - 2000 };
  assert.deepEqual(ids({ questions: [question("b", same), question("a", same)] }), ["question:atlas:a", "question:atlas:b"]);
});

const EXCLUDED: readonly { name: string; parts: Partial<DecisionSources> }[] = [
  { name: "an answered question", parts: { questions: [question("done", { answer: { kind: "skip" } })] } },
  { name: "an expired permission request", parts: { permissions: [permission("old", { expires_at_ms: NOW })] } },
  { name: "a tool call that is no longer awaiting approval", parts: { approvals: [approval("ran", { state: "complete" })] } },
  { name: "a proposal whose plan was already submitted", parts: { proposals: [proposal("p")], submittedPlanIds: ["plan-p"] } },
  { name: "a proposal the owner approved", parts: { proposals: [proposal("p", { state: "approved", resolved_at_ms: NOW })] } },
  { name: "a proposal the owner declined", parts: { proposals: [proposal("p", { state: "declined", resolved_at_ms: NOW, note: "Two is enough" })] } },
  { name: "a proposal the owner sent back with notes", parts: { proposals: [proposal("p", { state: "revising", resolved_at_ms: NOW, revision: 1 })] } },
];

for (const { name, parts } of EXCLUDED) {
  test(`${name} is not waiting`, () => {
    assert.deepEqual(ids(parts), []);
  });
}

const POSITION_CASES: readonly { name: string; selectedId: string | null; lastPosition: number; expected: number }[] = [
  { name: "follows the selected card when earlier cards resolve", selectedId: "question:atlas:c", lastPosition: 5, expected: 2 },
  { name: "stays at the same place when the selected card resolves", selectedId: "question:atlas:gone", lastPosition: 1, expected: 1 },
  { name: "steps back when the last card resolves", selectedId: "question:atlas:gone", lastPosition: 3, expected: 2 },
  { name: "starts on the first card", selectedId: null, lastPosition: 0, expected: 0 },
];

for (const { name, selectedId, lastPosition, expected } of POSITION_CASES) {
  test(`the pager ${name}`, () => {
    const queue = buildDecisionQueue(sources({ questions: ["a", "b", "c"].map((id, index) => question(id, { created_at_ms: index })) }), NOW);
    assert.equal(cardPosition(queue, selectedId, lastPosition), expected);
  });
}

test("the pager rests at zero on an empty queue", () => {
  assert.equal(cardPosition([], "question:atlas:gone", 4), 0);
});

test("a plan advances to the next waiting card and only stays visible as the last receipt", () => {
  const declined = proposal("p", { state: "declined", resolved_at_ms: NOW, note: "Two is enough" });
  const proposals = [declined, proposal("other", { state: "approved", resolved_at_ms: NOW })];
  const queue = buildDecisionQueue(sources({ questions: [question("a", { created_at_ms: 1 }), question("b", { created_at_ms: 2 })], proposals }), NOW);
  assert.deepEqual(queue.map((decision) => decision.id), ["question:atlas:a", "question:atlas:b"]);

  const shown = commandCenterCards(queue, proposals, "plan:p");
  assert.equal(shown, queue);
  assert.equal(cardPosition(shown, "plan:p", 1), 1);

  assert.equal(commandCenterCards(queue, proposals, "question:atlas:a"), queue);
  assert.equal(commandCenterCards(queue, proposals, null), queue);
  assert.equal(commandCenterCards(queue, proposals, "plan:unknown"), queue);
  assert.deepEqual(commandCenterCards([], proposals, "plan:p").map((decision) => decision.id), ["plan:p"]);
});

test("a plan sent back with notes stays on screen like any other answer", () => {
  const revising = proposal("p", { state: "revising", resolved_at_ms: NOW, revision: 2 });
  assert.deepEqual(commandCenterCards([], [revising], "plan:p"), [{ kind: "plan", id: "plan:p", createdAtMs: revising.created_at_ms, proposal: revising }]);
});

test("a plan proposed again under its ID waits again", () => {
  assert.deepEqual(ids({ proposals: [proposal("p", { revision: 2 })] }), ["plan:p"]);
});

test("a plan still waiting is in the queue once, never added again", () => {
  const proposals = [proposal("p")];
  const queue = buildDecisionQueue(sources({ proposals }), NOW);
  assert.equal(commandCenterCards(queue, proposals, "plan:p"), queue);
});

const AGE_CASES: readonly (readonly [number, string])[] = [
  [20_000, "now"],
  [4 * 60_000, "4m"],
  [3 * 3_600_000, "3h"],
  [50 * 3_600_000, "2d"],
];

for (const [elapsedMs, expected] of AGE_CASES) {
  test(`a card ${elapsedMs}ms old reads ${expected}`, () => {
    assert.equal(formatAge(NOW, NOW + elapsedMs), expected);
  });
}

test("a prompt splits into the question, short notes and its evidence", () => {
  const chart = JSON.stringify({ version: 1, kind: "bar", title: "Evidence", unit: "minutes", items: [{ label: "Checks", value: 2 }] });
  const copy = questionCopy(["## Fix the race now, or ship?", "", "- The test fails 1 run in 12.", "- **Fixing it holds the release.**", "```goblin-ui", chart, "```"].join("\n"));
  assert.equal(copy.question, "Fix the race now, or ship?");
  assert.deepEqual(copy.notes, [{ text: "The test fails 1 run in 12." }, { text: "Fixing it holds the release.", isStrong: true }]);
  assert.deepEqual(copy.evidence, [{ kind: "widget", widget: JSON.parse(chart) }]);
});

test("a question's evidence keeps its components and unreadable parts in the order they were written", () => {
  const surface = '{"version":"v0.9.1","createSurface":{"surfaceId":"s","catalogId":"https://a2ui.org/specification/v0_9_1/catalogs/basic/catalog.json"}}';
  const drawing = JSON.stringify({ version: 1, kind: "drawing", title: "Sketch", strokes: [{ tone: "accent", points: [{ x: 0, y: 0 }, { x: 100, y: 100 }] }] });
  const prompt = ["Which layout?", "```a2ui", surface, "```", "```goblin-ui", "<svg onload=alert(1)>", "```", "```goblin-ui", drawing, "```"].join("\n");
  assert.deepEqual(questionCopy(prompt).evidence, [{ kind: "a2ui", raw: surface }, { kind: "invalid" }, { kind: "widget", widget: JSON.parse(drawing) }]);
});

test("a one-line prompt has no notes and no evidence", () => {
  assert.deepEqual(questionCopy("Which task should run first?"), { question: "Which task should run first?", notes: [], evidence: [] });
});

test("a chosen option answers by its index and Other answers with the typed text", () => {
  assert.deepEqual(questionDecision(questionOptionId(1), ""), { kind: "choice", index: 1 });
  assert.deepEqual(questionDecision("other", "  Ask Moss first  "), { kind: "custom", text: "Ask Moss first" });
});

test("a permission request maps its one-time options by what they do", () => {
  assert.deepEqual(permissionChoices(permission("p")), { allowIndex: 0, rejectIndex: 1 });
  assert.deepEqual(permissionChoices(permission("p", { options: [{ index: 3, kind: "reject_once", label: "No" }] })), { allowIndex: null, rejectIndex: 3 });
});

test("an agent that needs a sign-in waits as one card by the age of its sign-out", () => {
  const signIn = { kind: "sign_in" as const, id: "sign-in-codex-default", agent_id: "codex", agent_name: "Codex", account: "default", cause: "not_signed_in" as const, created_at_ms: NOW - 6000 };
  assert.deepEqual(ids({ signIns: [signIn], questions: [question("q", { created_at_ms: NOW - 5000 })] }), ["sign-in:sign-in-codex-default", "question:atlas:q"]);
});

test("a spend request waits by its age beside the other cards", () => {
  const spend = { kind: "spend" as const, id: "spend-1", task_id: "quest", quest: "Fix login", chat_id: "pip", agent_id: "pi-acp", agent_name: "Pi", provider: "openrouter", provider_name: "OpenRouter", created_at_ms: NOW - 8000 };
  assert.deepEqual(ids({ spends: [spend], questions: [question("q", { created_at_ms: NOW - 5000 })] }), ["spend:spend-1", "question:atlas:q"]);
});

test("a spend request and all owner decisions precede an older shipped notice", () => {
  const waiting = sources({
    budgets: [{ kind: "budget_spent", id: "spent", task_id: "fix", project_id: "atlas", title: "Fix the parser", repairs: 2, why: "No repairs left.", created_at_ms: NOW - 1 }],
    spends: [{ kind: "spend", id: "request", task_id: "quest", quest: "Fix login", chat_id: "pip", agent_id: "pi-acp", agent_name: "Pi", provider: "openrouter", provider_name: "OpenRouter", created_at_ms: NOW }],
    events: [
      { kind: "shipped", id: "notice-landed", task_id: "done", title: "Done", created_at_ms: 1 },
      { kind: "review", id: "review-login", entry_id: "login", project_id: "atlas", task_id: "login", title: "Login", head: "a".repeat(40), gate_id: "checks", sha256: "b".repeat(64), created_at_ms: 2 },
      { kind: "update_ready", id: "notice-update", name: "Agent", version: "2", created_at_ms: 3 },
      { kind: "ceo_stopped", id: "notice-stopped", state: "failed", created_at_ms: 4 },
    ],
  });

  const queue = ids(waiting);

  assert.deepEqual(queue, ["budget:spent", "spend:request", "landing:login", "notice-update", "notice-stopped", "notice-landed"]);
});

test("a quest whose repairs are used up waits by its age beside the other cards", () => {
  const budget = { kind: "budget_spent" as const, id: "budget-fix", task_id: "fix", project_id: "atlas", title: "Fix the parser", repairs: 2, why: "Its checking allows 2 automatic repairs and all of them are used.", created_at_ms: NOW - 1000 };
  assert.deepEqual(ids({ budgets: [budget], questions: [question("q", { created_at_ms: NOW - 5000 })] }), ["question:atlas:q", "budget:budget-fix"]);
});

test("a key the work needs waits by its age beside the other cards", () => {
  const key = { kind: "key" as const, id: "key-hero", project_id: "atlas", asked_by: { role: "ceo" as const, chat_id: "ceo" }, need: { kind: "provider_key" as const, provider: "openrouter", provider_name: "OpenRouter" }, receives: "Every agent signed in with OpenRouter receives it, in every project", why: "Make the hero image", created_at_ms: NOW - 1000 };
  assert.deepEqual(ids({ keys: [key], questions: [question("q", { created_at_ms: NOW - 5000 })] }), ["question:atlas:q", "key:key-hero"]);
});
