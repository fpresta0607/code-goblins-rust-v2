import assert from "node:assert/strict";
import test from "node:test";
import { readDecisionModel, type Ceiling, type DecisionModel, type ModelCard } from "../decision-model-api.ts";
import SETTINGS from "../gallery/decision-model.json" with { type: "json" };
import {
  callsDetail,
  callsName,
  cardChanges,
  ceilingName,
  engineAmount,
  engineMoney,
  failureMoment,
  grantedDetail,
  grantedIds,
  grantedNames,
  nextCap,
  nextCeiling,
  priceWords,
  providerOf,
  sentLine,
  settingsChange,
} from "./decision-model-rules.ts";

const MODEL = readDecisionModel(SETTINGS);
const [CHEAP, PRICED_OVER, UNPRICED] = MODEL.choices;
const [ATLAS, LEDGER] = MODEL.projects;
const PROVIDER = MODEL.provider?.name ?? "";
const UTC = "UTC";
const usd = (per_million: number): Ceiling => ({ per_million, currency: "USD" });
const withModel = (change: Partial<DecisionModel>): DecisionModel => ({ ...MODEL, ...change });
const card = (changes: ModelCard["changes"]): ModelCard => ({ id: "card-1", at_ms: 0, digest: "d".repeat(64), text: "The CEO proposes.", changes });

const CAPS: readonly (readonly [number, "down" | "up", number | null])[] = [
  [200, "down", 100],
  [200, "up", 500],
  [0, "down", null],
  [1000, "up", null],
  [0, "up", 10],
  [150, "down", 100],
  [150, "up", 200],
];

for (const [cap, direction, expected] of CAPS) {
  test(`the cap ${cap} goes ${direction} to ${expected}`, () => {
    assert.equal(nextCap(cap, direction), expected);
  });
}

const CEILINGS: readonly (readonly [string, Ceiling | null, "down" | "up", string | null, { ceiling: Ceiling | null } | null])[] = [
  ["a step down", usd(1), "down", "USD", { ceiling: usd(0.5) }],
  ["a step up", usd(1), "up", "USD", { ceiling: usd(2) }],
  ["from between two steps down", usd(1.5), "down", "USD", { ceiling: usd(1) }],
  ["from between two steps up", usd(1.5), "up", "USD", { ceiling: usd(2) }],
  ["nothing under the lowest step", usd(0.1), "down", "USD", null],
  ["no ceiling past the top step", usd(1000), "up", "USD", { ceiling: null }],
  ["the top step under no ceiling", null, "down", "USD", { ceiling: usd(1000) }],
  ["nothing above no ceiling", null, "up", "USD", null],
  ["nothing without a currency to set it in", null, "down", null, null],
  ["the ceiling's own currency kept", { per_million: 1, currency: "EUR" }, "up", "USD", { ceiling: { per_million: 2, currency: "EUR" } }],
];

for (const [name, ceiling, direction, currency, expected] of CEILINGS) {
  test(`the ceiling moves by ${name}`, () => {
    assert.deepEqual(nextCeiling(ceiling, direction, currency), expected);
  });
}

const AMOUNTS: readonly (readonly [number, string])[] = [
  [0.0031, "0.0031"],
  [0.000041, "0.000041"],
  [0.0000001, "0.0000001"],
  [1, "1"],
  [0.1, "0.1"],
  [1.4, "1.4"],
  [0, "0"],
];

for (const [amount, shown] of AMOUNTS) {
  test(`the engine's ${amount} is shown as ${shown}, never rounded`, () => {
    assert.equal(engineAmount(amount), shown);
  });
}

test("money carries the engine's currency, or none when the engine names none", () => {
  assert.equal(engineMoney(0.0031, "USD"), "0.0031 USD");
  assert.equal(engineMoney(0.0031, null), "0.0031");
});

test("a price is the engine's input and output per million in the list's currency", () => {
  assert.equal(priceWords(CHEAP, "USD"), `${CHEAP.input_price} in, ${CHEAP.output_price} out per million USD`);
  assert.equal(priceWords(PRICED_OVER, null), `${PRICED_OVER.input_price} in, ${PRICED_OVER.output_price} out per million`);
  assert.equal(priceWords(UNPRICED, "USD"), "No price listed");
});

test("the ceiling is named with its currency, and its absence plainly", () => {
  assert.equal(ceilingName(usd(1)), "1 USD ceiling");
  assert.equal(ceilingName(null), "No ceiling");
});

test("today's calls are counted against the cap with what the engine reports of their cost", () => {
  assert.equal(callsName(MODEL), "14 of 200 calls");
  assert.equal(callsDetail(MODEL, UTC), "in 24 hours, 1 uncertain, 0.0031 USD spent, at most 0.0023 USD a call, frees Dec 9, 2026, 12:00 AM");
});

test("an unpriced model's calls carry no money at all", () => {
  assert.equal(callsDetail(withModel({ window: { calls: 3, uncertain: 0 } }), UTC), "in 24 hours");
});

test("a grant says who made it and when, and a project not granted says nothing", () => {
  assert.equal(grantedDetail(ATLAS, UTC), "granted by you, Dec 8");
  assert.equal(grantedDetail({ ...ATLAS, granted_by: "v1_import", granted_at_ms: undefined }, UTC), "granted by the V1 import");
  assert.equal(grantedDetail(LEDGER, UTC), undefined);
});

const GRANTS: readonly (readonly [string, string, boolean, readonly string[]])[] = [
  ["granting one more keeps the engine's order", LEDGER.id, true, [ATLAS.id, LEDGER.id]],
  ["revoking leaves the rest", ATLAS.id, false, []],
  ["granting a granted project changes nothing", ATLAS.id, true, [ATLAS.id]],
  ["revoking a project not granted changes nothing", LEDGER.id, false, [ATLAS.id]],
];

for (const [name, projectId, isGranted, expected] of GRANTS) {
  test(`the whole list is sent: ${name}`, () => {
    assert.deepEqual(grantedIds(MODEL, projectId, isGranted), expected);
  });
}

test("what is sent and to whom is said in plain words", () => {
  assert.equal(sentLine([ATLAS.name], PROVIDER), `Briefs from ${ATLAS.name} will be sent to ${PROVIDER}`);
  assert.equal(sentLine([ATLAS.name, LEDGER.name], PROVIDER), `Briefs from ${ATLAS.name} and ${LEDGER.name} will be sent to ${PROVIDER}`);
  assert.deepEqual(grantedNames(MODEL), [ATLAS.name]);
  assert.equal(providerOf(withModel({ provider: null })), "its provider");
});

test("a change carries the whole of the settings and keeps the automatic model automatic", () => {
  assert.deepEqual(settingsChange(MODEL, { enabled: false }), {
    revision: MODEL.revision,
    enabled: false,
    provider_id: MODEL.provider?.id,
    model_id: null,
    daily_cap: MODEL.daily_cap,
    confidence_floor: MODEL.confidence_floor,
    uses: MODEL.uses,
    lane_may_go_down: MODEL.lane_may_go_down,
  });
});

test("a change keeps the owner's own model unless he picks another", () => {
  const own = withModel({ model: { ...PRICED_OVER, is_owner_choice: true } });
  assert.equal(settingsChange(own, { daily_cap: 100 }).model_id, PRICED_OVER.id);
  assert.equal(settingsChange(own, { model_id: null }).model_id, null);
  assert.equal(settingsChange(MODEL, { model_id: UNPRICED.id }).model_id, UNPRICED.id);
});

test("a change with no provider names none", () => {
  assert.equal(settingsChange(withModel({ provider: null, model: null }), { enabled: true }).provider_id, null);
});

test("the last failure says when", () => {
  assert.equal(failureMoment(MODEL.last_failure?.at_ms ?? 0, UTC), "Last failure Dec 8, 2026, 8:00 PM");
});

test("a card names each change against the settings now", () => {
  assert.deepEqual(cardChanges(card({ model_id: PRICED_OVER.id, daily_cap: 100, project_ids: [ATLAS.id, LEDGER.id] }), MODEL), [
    { kind: "model", text: `${PRICED_OVER.name} in place of ${CHEAP.name}`, isOverCeiling: true },
    { kind: "cap", text: "At most 100 calls in 24 hours, now 200" },
    { kind: "sent", text: `Briefs from ${LEDGER.name} will be sent to ${PROVIDER}` },
  ]);
});

test("a card that stops a project's briefs says so", () => {
  assert.deepEqual(cardChanges(card({ project_ids: [] }), MODEL), [{ kind: "stopped", text: `Briefs from ${ATLAS.name} will no longer be sent` }]);
});

test("a card that changes nothing says so", () => {
  assert.deepEqual(cardChanges(card({ model_id: CHEAP.id, daily_cap: MODEL.daily_cap, project_ids: [ATLAS.id] }), MODEL), [{ kind: "none", text: "Nothing would change" }]);
});

test("a card naming a model or project the settings do not list shows its id", () => {
  assert.deepEqual(
    cardChanges(card({ model_id: "lab/unlisted", project_ids: [ATLAS.id, "orbit"] }), MODEL).map((change) => change.text),
    [`lab/unlisted in place of ${CHEAP.name}`, `Briefs from orbit will be sent to ${PROVIDER}`],
  );
});
