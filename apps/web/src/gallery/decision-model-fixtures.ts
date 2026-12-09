import { readDecisionModel, readDecisions, readQuestRoute, type DecisionModel, type ModelCard, type QuestRoute } from "../decision-model-api";
import type { DecisionModelActions } from "../ui/settings/decision-model-section";
import DECISIONS_REPLY from "./decision-model-decisions.json" with { type: "json" };
import SETTINGS_REPLY from "./decision-model.json" with { type: "json" };
import { noop } from "./fixtures";
import ROUTE_REPLY from "./quest-route.json" with { type: "json" };

export const GALLERY_TIME_ZONE = "UTC";
export const DECISION_MODEL = readDecisionModel(SETTINGS_REPLY);
export const DECISIONS = readDecisions(DECISIONS_REPLY);
export const ROUTE = readQuestRoute(ROUTE_REPLY, "task-17");

const unpriced = DECISION_MODEL.choices.find((choice) => choice.input_price === undefined) ?? DECISION_MODEL.choices[0];
const priced = DECISION_MODEL.choices.find((choice) => choice.is_over_ceiling && choice.input_price !== undefined) ?? DECISION_MODEL.choices[0];

export const UNPRICED_MODEL: DecisionModel = {
  ...DECISION_MODEL,
  enabled: false,
  state: "off",
  model: { ...unpriced, is_owner_choice: true },
  choices: DECISION_MODEL.choices.map((choice) => ({ ...choice, is_owner_choice: choice.id === unpriced.id })),
  window: { calls: 0, uncertain: 0, is_spend_bounded: false },
  last_failure: undefined,
};

export const NEEDS_KEY_MODEL: DecisionModel = { ...DECISION_MODEL, state: "needs_key", provider: DECISION_MODEL.provider && { ...DECISION_MODEL.provider, key_is_set: false }, ceiling: null, last_failure: undefined };

export const PROPOSAL: ModelCard = {
  id: "card-widen",
  at_ms: DECISION_MODEL.last_failure?.at_ms ?? 0,
  digest: "d".repeat(64),
  text: `The CEO proposes that the decision model ask ${priced.name} at ${priced.input_price} in and ${priced.output_price} out per million tokens, make at most 100 calls in any 24 hours, send briefs from ${DECISION_MODEL.projects.map((project) => project.name).join(", ")}.`,
  changes: { model_id: priced.id, daily_cap: 100, project_ids: DECISION_MODEL.projects.map((project) => project.id) },
};

export const NOT_ASKED_ROUTE: QuestRoute = {
  ...ROUTE,
  class: "build",
  class_by: "rules",
  stages: ROUTE.stages.slice(0, 1),
  tier: "standard",
  tier_raises: ROUTE.tier_raises.slice(0, 1),
  decision: ROUTE.decision && { call_id: 40, use: "kind", item: "task-17", task_id: "task-17", project_id: "ledger", at_ms: ROUTE.decision.at_ms, model: null, outcome: "not_asked", reason: "not_granted", rules_class: "build", class: "build" },
};

export const IDLE_ACTIONS: DecisionModelActions = {
  onSetEnabled: noop,
  onChooseModel: noop,
  onSetCap: noop,
  onSetCeiling: noop,
  onSetGranted: noop,
  onRetry: noop,
};
