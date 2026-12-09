import assert from "node:assert/strict";
import test from "node:test";
import { ApiError } from "./client.ts";
import { createDecisionModelClient, MAX_CARD_TEXT_BYTES, MAX_CARDS, MAX_DECISIONS, readCards, readDecisionModel, readDecisions, readQuestRoute } from "./decision-model-api.ts";
import DECISIONS from "./gallery/decision-model-decisions.json" with { type: "json" };
import SETTINGS from "./gallery/decision-model.json" with { type: "json" };
import ROUTE from "./gallery/quest-route.json" with { type: "json" };

const LINE_BREAK = String.fromCharCode(10);
const NUL = String.fromCharCode(0);
const NEXT_LINE = String.fromCharCode(0x85);
const RIGHT_TO_LEFT_OVERRIDE = String.fromCharCode(0x202e);
const FIRST_STRONG_ISOLATE = String.fromCharCode(0x2068);
const ROUTED_TASK = "task-17";
const DIGEST = "d".repeat(64);
const CARD = { id: "card-1", at_ms: 1_000, digest: DIGEST, text: "The CEO proposes that the decision model make at most 100 calls in any 24 hours, send briefs from Atlas.", changes: { daily_cap: 100, project_ids: ["atlas"] } };

type Json = Record<string, unknown>;
const model = SETTINGS.decision_model;
const withModel = (change: Json) => ({ decision_model: { ...model, ...change } });
const withWindow = (change: Json) => withModel({ window: { ...model.window, ...change } });
const withChoice = (change: Json) => withModel({ choices: [{ ...model.choices[0], ...change }] });
const withProject = (change: Json) => withModel({ projects: [{ ...model.projects[0], ...change }] });
const [firstDecision] = DECISIONS.decisions;
const withDecision = (change: Json) => ({ decisions: [{ ...firstDecision, ...change }] });
const withCard = (change: Json) => ({ cards: [{ ...CARD, ...change }] });
const route = ROUTE.route;
const withRoute = (change: Json) => ({ route: { ...route, ...change } });
const [planStage] = route.stages;
const withStage = (change: Json) => withRoute({ stages: [{ ...planStage, ...change }] });
const withRouteDecision = (change: Json) => withRoute({ decision: { ...route.decision, ...change } });

test("the settings fixture reads whole", () => {
  assert.deepEqual(readDecisionModel(SETTINGS), SETTINGS.decision_model);
});

test("the decisions fixture reads whole", () => {
  assert.deepEqual(readDecisions(DECISIONS), DECISIONS.decisions);
});

test("the route fixture reads whole for its own task", () => {
  assert.deepEqual(readQuestRoute(ROUTE, ROUTED_TASK), ROUTE.route);
});

test("a card in the engine's shape reads whole", () => {
  assert.deepEqual(readCards({ cards: [CARD] }), [CARD]);
});

const ACCEPTED_SETTINGS: readonly (readonly [string, unknown])[] = [
  ["an engine with no provider, model or ceiling", withModel({ provider: null, model: null, choices: [], ceiling: null })],
  ["a model with no price", withModel({ model: model.choices[2], price_list: undefined })],
  ["a window with no money", withWindow({ spent: undefined, worst_case_per_call: undefined, worst_case_per_day: undefined, frees_at_ms: undefined, is_spend_bounded: false })],
  ["a day's worst case of zero", withWindow({ worst_case_per_day: 0 })],
  ["a project granted by the V1 import", withProject({ granted_by: "v1_import" })],
  ["a project name of markup, kept as text", withProject({ name: "<img src=x onerror=alert(1)>" })],
  ["a project name of 256 bytes", withProject({ name: "p".repeat(256) })],
  ["a daily cap of 0", withModel({ daily_cap: 0 })],
  ["a daily cap of 1000", withModel({ daily_cap: 1000 })],
  ["a changed provider address", withModel({ state: "address_changed" })],
];

for (const [name, value] of ACCEPTED_SETTINGS) {
  test(`settings with ${name} are read`, () => {
    assert.ok(readDecisionModel(value));
  });
}

const REFUSED_SETTINGS: readonly (readonly [string, unknown])[] = [
  ["an unknown field", withModel({ html: "<b>x</b>" })],
  ["an unknown wrapper field", { ...SETTINGS, revision: 1 }],
  ["an unknown provider field", withModel({ provider: { ...model.provider, address: "https://example.org" } })],
  ["an unknown model field", withChoice({ context_tokens: 1 })],
  ["an unknown window field", withWindow({ spend_per_week: 1 })],
  ["an unknown project field", withProject({ path: "/projects/atlas" })],
  ["an unknown state", withModel({ state: "paused" })],
  ["an unknown reason of the last failure", withModel({ last_failure: { at_ms: 1, reason: "busy" } })],
  ["one price without the other", withChoice({ output_price: undefined })],
  ["a negative price", withChoice({ input_price: -1 })],
  ["a price over the engine's bound", withChoice({ input_price: 1001 })],
  ["a cap over 1000", withModel({ daily_cap: 1001 })],
  ["a fractional cap", withModel({ daily_cap: 1.5 })],
  ["a floor under 0.6", withModel({ confidence_floor: 0.5 })],
  ["a ceiling of zero", withModel({ ceiling: { per_million: 0, currency: "USD" } })],
  ["a ceiling in a lower-case currency", withModel({ ceiling: { per_million: 1, currency: "usd" } })],
  ["a negative spend", withWindow({ spent: -0.01 })],
  ["a spend that is not finite", withWindow({ spent: Number.POSITIVE_INFINITY })],
  ["a negative worst case for a day", withWindow({ worst_case_per_day: -0.46 })],
  ["a worst case for a day that is not finite", withWindow({ worst_case_per_day: Number.NaN })],
  ["a worst case for a day over the money bound", withWindow({ worst_case_per_day: 1_000_001 })],
  ["a worst case for a day written as text", withWindow({ worst_case_per_day: "0.46" })],
  ["no word on whether spend is bounded", withWindow({ is_spend_bounded: undefined })],
  ["a bound written as text", withWindow({ is_spend_bounded: "true" })],
  ["a project name with a line break", withProject({ name: `Atlas${LINE_BREAK}Forged` })],
  ["a project name with a NUL", withProject({ name: `Atlas${NUL}` })],
  ["a project name with a C1 control", withProject({ name: `Atlas${NEXT_LINE}` })],
  ["a project name that reverses its reading", withProject({ name: `${RIGHT_TO_LEFT_OVERRIDE}saltA` })],
  ["a project name with an isolate", withProject({ name: `${FIRST_STRONG_ISOLATE}Atlas` })],
  ["a blank project name", withProject({ name: "   " })],
  ["a project name over 256 bytes", withProject({ name: "p".repeat(257) })],
  ["a project id that is a path", withProject({ id: "../atlas" })],
  ["two projects with one id", withModel({ projects: [model.projects[0], model.projects[0]] })],
  ["two choices with one id", withModel({ choices: [model.choices[0], model.choices[0]] })],
  ["more than 64 choices", withModel({ choices: Array.from({ length: 65 }, (_, index) => ({ ...model.choices[0], id: `model-${index}` })) })],
  ["more than 512 projects", withModel({ projects: Array.from({ length: 513 }, (_, index) => ({ id: `project-${index}`, name: "P", may_send: false })) })],
  ["a model name with a line break", withChoice({ name: `Flash${LINE_BREAK}` })],
  ["a price source with a direction override", withModel({ price_list: { ...model.price_list, source: `list${RIGHT_TO_LEFT_OVERRIDE}` } })],
  ["a grant by someone else", withProject({ granted_by: "ceo" })],
  ["a reply that is not an object", "decision model"],
];

for (const [name, value] of REFUSED_SETTINGS) {
  test(`settings with ${name} are refused`, () => {
    assert.throws(() => readDecisionModel(value), { message: "The controller returned a decision model this screen does not understand." });
  });
}

const REFUSED_DECISIONS: readonly (readonly [string, unknown])[] = [
  ["an unknown field", withDecision({ text: "model words" })],
  ["an unknown outcome", withDecision({ outcome: "guessed" })],
  ["an unknown reason", withDecision({ reason: "tired" })],
  ["an unknown class", withDecision({ class: "implementation" })],
  ["an unknown effect", withDecision({ effect: "lowered" })],
  ["a confidence over 1", withDecision({ confidence: 1.2 })],
  ["a negative cost", withDecision({ cost: -1 })],
  ["an item with a line break", withDecision({ item: `task-17${LINE_BREAK}task-18` })],
  ["a model with a direction override", withDecision({ model: `${firstDecision.model}${RIGHT_TO_LEFT_OVERRIDE}` })],
  ["an item over 256 bytes", withDecision({ item: "i".repeat(257) })],
  ["more than 200 decisions", { decisions: Array.from({ length: MAX_DECISIONS + 1 }, () => firstDecision) }],
  ["an unknown wrapper field", { ...DECISIONS, more: true }],
];

for (const [name, value] of REFUSED_DECISIONS) {
  test(`decisions with ${name} are refused`, () => {
    assert.throws(() => readDecisions(value), { message: "The controller returned decisions this screen does not understand." });
  });
}

test("a card text of markup is read as text", () => {
  assert.equal(readCards(withCard({ text: "<b>bold</b><img src=x onerror=alert(1)>" }))[0].text, "<b>bold</b><img src=x onerror=alert(1)>");
});

test(`a card text of ${MAX_CARD_TEXT_BYTES} bytes is read`, () => {
  assert.equal(readCards(withCard({ text: "t".repeat(MAX_CARD_TEXT_BYTES) }))[0].text.length, MAX_CARD_TEXT_BYTES);
});

const NAME_HIDING = [0x061c, 0x00ad, 0x180e, 0x2028, 0x2029, 0x2060, 0x2061, 0x2062, 0x2063, 0x2064, 0xfeff];

for (const code of NAME_HIDING) {
  const hidden = String.fromCharCode(code);
  const label = `U+${code.toString(16).toUpperCase().padStart(4, "0")}`;
  const PLACES: readonly (readonly [string, () => unknown])[] = [
    ["a project name", () => readDecisionModel(withProject({ name: `At${hidden}las` }))],
    ["a provider name", () => readDecisionModel(withModel({ provider: { ...model.provider, name: `${model.provider.name}${hidden}` } }))],
    ["a model name", () => readDecisionModel(withChoice({ name: `${model.choices[0].name}${hidden}` }))],
    ["a model id", () => readDecisionModel(withChoice({ id: `${model.choices[0].id}${hidden}` }))],
    ["a card's model id", () => readCards(withCard({ changes: { ...CARD.changes, model_id: `lab/model${hidden}` } }))],
    ["a stage's model", () => readQuestRoute(withStage({ model: `lead${hidden}model` }), ROUTED_TASK)],
    ["a decision's proposal", () => readDecisions(withDecision({ proposed: `deb${hidden}ug` }))],
    ["a route decision's proposal", () => readQuestRoute(withRouteDecision({ proposed: `deb${hidden}ug` }), ROUTED_TASK)],
  ];
  for (const [place, read] of PLACES) {
    test(`${place} holding ${label}, which hides or reorders, is refused whole`, () => {
      assert.throws(read);
    });
  }
}

test("a zero-width space in a project name is read, as the engine writes them into titles", () => {
  assert.equal(readDecisionModel(withProject({ name: "At\u200blas" })).projects[0].name, "At\u200blas");
});

const REFUSED_CARDS: readonly (readonly [string, unknown])[] = [
  ["an unknown field", withCard({ revision: 7 })],
  ["an unknown change", withCard({ changes: { ...CARD.changes, ceiling: 2 } })],
  ["a change without its projects", withCard({ changes: { daily_cap: 100 } })],
  ["a digest that is not hex", withCard({ digest: "z".repeat(64) })],
  ["a short digest", withCard({ digest: "d".repeat(63) })],
  ["a text with a line break", withCard({ text: `Fine.${LINE_BREAK}Forged.` })],
  ["a text that reverses its reading", withCard({ text: `Send ${RIGHT_TO_LEFT_OVERRIDE}saltA` })],
  ["a blank text", withCard({ text: " " })],
  ["a text over its bound", withCard({ text: "t".repeat(MAX_CARD_TEXT_BYTES + 1) })],
  ["a cap over 1000", withCard({ changes: { ...CARD.changes, daily_cap: 1001 } })],
  ["a project id that is a path", withCard({ changes: { ...CARD.changes, project_ids: ["../atlas"] } })],
  ["a project named twice", withCard({ changes: { ...CARD.changes, project_ids: ["atlas", "atlas"] } })],
  ["two cards with one id", { cards: [CARD, CARD] }],
  ["more than 16 cards", { cards: Array.from({ length: MAX_CARDS + 1 }, (_, index) => ({ ...CARD, id: `card-${index}` })) }],
];

for (const [name, value] of REFUSED_CARDS) {
  test(`cards with ${name} are refused`, () => {
    assert.throws(() => readCards(value), { message: "The controller returned proposals this screen does not understand." });
  });
}

const ACCEPTED_ROUTES: readonly (readonly [string, unknown])[] = [
  ["no stages, as without a policy", withRoute({ stages: [] })],
  ["a stage reason left empty", withStage({ reason: "" })],
  ["a stage with no effort", withStage({ effort: undefined })],
  ["a stage reason of markup", withStage({ reason: "<script>alert(1)</script>" })],
  ["a stage with every need unknown", withStage({ needs: planStage.needs.map((need) => ({ ...need, model: null })) })],
  ["a decision with no model", withRouteDecision({ model: null, outcome: "not_asked", reason: "not_granted" })],
  ["a decision that names its task by item alone", withRouteDecision({ task_id: undefined })],
];

for (const [name, value] of ACCEPTED_ROUTES) {
  test(`a route with ${name} is read`, () => {
    assert.ok(readQuestRoute(value, ROUTED_TASK));
  });
}

const REFUSED_ROUTES: readonly (readonly [string, unknown])[] = [
  ["an unknown field", withRoute({ html: "<b>x</b>" })],
  ["an unknown stage field", withStage({ skills: [] })],
  ["an unknown need field", withStage({ needs: [{ ...planStage.needs[0], weight: 1 }] })],
  ["an unknown stage", withStage({ stage: "deploy" })],
  ["an unknown axis", withStage({ needs: [{ axis: "taste", need: 0.5, model: null }] })],
  ["one axis twice", withStage({ needs: [planStage.needs[0], planStage.needs[0]] })],
  ["one stage twice", withRoute({ stages: [planStage, planStage] })],
  ["a need over 1", withStage({ needs: [{ ...planStage.needs[0], need: 1.5 }] })],
  ["an unknown effort", withStage({ effort: "max" })],
  ["an unknown class", withRoute({ class: "implementation" })],
  ["an owner's class", withRoute({ class_by: "owner" })],
  ["a tier raise that lowers", withRoute({ tier_raises: [{ from: "deep", to: "standard", by: "rules", reason: "" }] })],
  ["a stage reason with a line break", withStage({ reason: `eligible${LINE_BREAK}forged` })],
  ["a lane that reverses its reading", withStage({ lane: `build${RIGHT_TO_LEFT_OVERRIDE}` })],
  ["a model with a NUL", withStage({ model: `lead${NUL}` })],
  ["a fallback with a line break", withStage({ fallback: [`deep${LINE_BREAK}`] })],
  ["more than 16 fallbacks", withStage({ fallback: Array.from({ length: 17 }, (_, index) => `lane-${index}`) })],
  ["another task's decision", withRouteDecision({ item: "task-18", task_id: "task-18" })],
  ["a triage decision", withRouteDecision({ use: "triage" })],
];

for (const [name, value] of REFUSED_ROUTES) {
  test(`a route with ${name} is refused`, () => {
    assert.throws(() => readQuestRoute(value, ROUTED_TASK), { message: "The controller returned a route this screen does not understand." });
  });
}

type Sent = { path: string; init: RequestInit | undefined };

async function withFetch(reply: (path: string) => Response, act: (client: ReturnType<typeof createDecisionModelClient>) => Promise<unknown>): Promise<Sent[]> {
  const sent: Sent[] = [];
  const original = globalThis.fetch;
  globalThis.fetch = async (input, init) => {
    const path = String(input);
    sent.push({ path, init });
    return reply(path);
  };
  try {
    await act(createDecisionModelClient("owner-token"));
  } finally {
    globalThis.fetch = original;
  }
  return sent;
}

const json = (value: unknown, status = 200) => new Response(JSON.stringify(value), { status, headers: { "Content-Type": "application/json" } });

const CHANGE = { revision: 7, enabled: false, provider_id: model.provider.id, model_id: null, daily_cap: 200, confidence_floor: 0.8, uses: { kind: true, triage: false }, lane_may_go_down: true };

const WRITES: readonly (readonly [string, (client: ReturnType<typeof createDecisionModelClient>) => Promise<unknown>, string, unknown])[] = [
  ["a change", (client) => client.change(CHANGE), "/v2/decision-model", CHANGE],
  ["a grant", (client) => client.grant(7, ["atlas", "ledger"]), "/v2/decision-model/projects", { revision: 7, project_ids: ["atlas", "ledger"] }],
  ["a ceiling at the revision shown", (client) => client.setCeiling(7, { per_million: 2, currency: "USD" }), "/v2/decision-model/ceiling", { ceiling: { per_million: 2, currency: "USD" }, revision: 7 }],
  ["no ceiling at the revision shown", (client) => client.setCeiling(7, null), "/v2/decision-model/ceiling", { ceiling: null, revision: 7 }],
  ["an apply", (client) => client.applyCard(CARD), "/v2/decision-model/cards/card-1/apply", { digest: DIGEST }],
  ["a decline", (client) => client.declineCard(CARD), "/v2/decision-model/cards/card-1/decline", { digest: DIGEST }],
];

for (const [name, act, path, body] of WRITES) {
  test(`${name} is sent as exactly its body`, async () => {
    const sent = await withFetch(() => json(SETTINGS), act);
    assert.deepEqual(
      sent.map((request) => [request.path, request.init?.method, JSON.parse(String(request.init?.body))]),
      [[path, "POST", body]],
    );
  });
}

test("a stale card's refusal reaches the screen in the engine's words", async () => {
  const refusal = "the decision model settings changed since this card was written, so it applies nothing";
  await withFetch(
    () => json({ error: refusal }, 400),
    async (client) => {
      await assert.rejects(client.applyCard(CARD), (error: unknown) => error instanceof ApiError && error.status === 400 && error.message === refusal);
    },
  );
});

test("a route the engine has not recorded is a 404 the screen can tell apart", async () => {
  await withFetch(
    () => json({ error: "this task has no recorded route" }, 404),
    async (client) => {
      await assert.rejects(client.route("login-fix"), (error: unknown) => error instanceof ApiError && error.status === 404);
    },
  );
});

test("the decisions are asked for with their limit and the task's route by its own id", async () => {
  const sent = await withFetch(
    (path) => json(path.includes("route") ? { route: { ...route, decision: { ...route.decision, item: "a b", task_id: undefined } } } : DECISIONS),
    async (client) => {
      await client.decisions(5);
      await client.route("a b");
    },
  );
  assert.deepEqual(
    sent.map((request) => request.path),
    ["/v2/decision-model/decisions?limit=5", "/v2/tasks/a%20b/route"],
  );
});
