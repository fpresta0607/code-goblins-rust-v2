import test from "node:test";
import assert from "node:assert/strict";
import type { AgentModels } from "../settings-api";
import { choiceName, confirmsEffort, modelHint, withDefault } from "./agent-models.ts";

const MODELS: AgentModels = {
  models: [
    { id: "opus", name: "Opus", context_tokens: 1_000_000, input_price: 5, output_price: 25 },
    { id: "local", name: "Local" },
  ],
  modes: [],
  efforts: [{ id: "high", name: "High" }],
  settable_efforts: ["high"],
  selected: { model: "opus" },
  defaults: { model: "opus" },
  price_list: { source: "models.dev", dated_ms: 0, currency: "USD" },
};

for (const [model, currency, hint] of [
  [MODELS.models[0], "USD", "1M context, $5 in, $25 out"],
  [MODELS.models[0], undefined, "1M context"],
  [MODELS.models[1], "USD", ""],
] as const) {
  test(`a model's hint reads "${hint}" from what the catalog lists`, () => {
    assert.equal(modelHint(model, currency), hint);
  });
}

test("a choice reads as the agent named it, as the agent's own when unset, and as its ID when no longer reported", () => {
  assert.equal(choiceName(MODELS.models, "opus"), "Opus");
  assert.equal(choiceName(MODELS.models, undefined), "Agent's own");
  assert.equal(choiceName(MODELS.models, "retired"), "retired");
});

test("changing one part of the pick keeps the other while the pair works", () => {
  assert.deepEqual(withDefault(MODELS, "effort", "high"), { model: "opus", effort: "high" });
  assert.deepEqual(withDefault(MODELS, "model", null), { model: null, effort: null });
  assert.deepEqual(withDefault({ ...MODELS, defaults: { model: "opus", effort: "high" } }, "model", "opus"), { model: "opus", effort: "high" });
  assert.deepEqual(withDefault({ ...MODELS, defaults: { effort: "high" } }, "model", null), { model: null, effort: null });
});

test("a model the agent did not confirm its effort levels for is saved with no effort", () => {
  const picked = { ...MODELS, defaults: { model: "opus", effort: "high" } };
  assert.deepEqual(withDefault(picked, "model", "local"), { model: "local", effort: null });
  assert.deepEqual(withDefault({ ...picked, defaults: { model: "local" } }, "effort", "high"), { model: "local", effort: null });
});

test("choosing effort saves the reported model when there was no default", () => {
  assert.deepEqual(withDefault({ ...MODELS, defaults: {} }, "effort", "high"), { model: "opus", effort: "high" });
});

test("effort is offered only for the model that reported it", () => {
  assert.equal(confirmsEffort(MODELS, null), true);
  assert.equal(confirmsEffort(MODELS, "opus"), true);
  assert.equal(confirmsEffort(MODELS, "local"), false);
  assert.equal(confirmsEffort({ ...MODELS, selected: undefined }, "local"), false);
});
