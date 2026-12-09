import type { Decision, DecisionModel, ReasonCode, TaskClass } from "../decision-model-api.ts";
import type { Phrase } from "./phrase.ts";

export const REASON_WORDS: Readonly<Record<ReasonCode, string>> = {
  answered: "answered",
  below_floor: "below its confidence floor",
  off: "the decision model is off",
  not_granted: "project not granted",
  no_key: "no key saved",
  over_cap: "over its daily cap",
  timeout: "timed out",
  unreachable: "provider unreachable",
  key_rejected: "key refused",
  no_credit: "no credit left",
  rate_limited: "rate limited",
  http_error: "provider error",
  invalid_reply: "reply not understood",
  too_long: "reply too long",
  previous_call_uncertain: "an earlier call is uncertain",
  ask_held_secret: "the brief held a secret",
  ask_empty_or_long: "brief empty or too long",
  address_changed: "provider address changed",
  over_ceiling: "model over the price ceiling",
  settings_changed: "settings changed first",
};

export const CLASS_WORDS: Readonly<Record<TaskClass, string>> = {
  mechanical: "Mechanical",
  build: "Build",
  debug: "Debug",
  scout: "Scout",
  review: "Review",
  verification: "Verification",
  architecture: "Architecture",
  migration: "Migration",
  deployment: "Deployment",
  security: "Security",
  rescue: "Rescue",
};

export const STATE_WORDS: Readonly<Record<DecisionModel["state"], string>> = {
  off: "Off",
  on: "On",
  needs_key: "Needs a key",
  needs_model: "Needs a model",
  needs_projects: "Needs a project",
  over_cap: "Over its cap",
  address_changed: "Address changed",
  failing: "Failing",
};

const OUTCOME_WORDS: Readonly<Record<Decision["outcome"], string>> = {
  answered: "Answered",
  abstained: "Unsure",
  failed: "Failed",
  uncertain: "Uncertain",
  not_asked: "Not asked",
};

export function reasonWords(reason: ReasonCode): string {
  return REASON_WORDS[reason];
}

export function reasonName(reason: ReasonCode): string {
  const words = REASON_WORDS[reason];
  return `${words.charAt(0).toUpperCase()}${words.slice(1)}`;
}

export function classWord(taskClass: TaskClass): string {
  return CLASS_WORDS[taskClass];
}

export function lowerClassWord(taskClass: TaskClass): string {
  return CLASS_WORDS[taskClass].toLowerCase();
}

export function outcomeWord(outcome: Decision["outcome"]): string {
  return OUTCOME_WORDS[outcome];
}

export function decisionLine(decision: Decision): Phrase {
  const outcome = OUTCOME_WORDS[decision.outcome];
  if (decision.outcome !== "answered") return [`${outcome}, ${REASON_WORDS[decision.reason]}`];
  const answered: Phrase = decision.proposed === undefined ? [outcome] : [`${outcome} `, { name: decision.proposed }];
  const { rules_class: rulesClass, class: settled } = decision;
  if (decision.effect === "kept_rules" && rulesClass) return [...answered, `, kept ${lowerClassWord(rulesClass)}`];
  if (rulesClass && settled && settled !== rulesClass) return [...answered, `, rules said ${lowerClassWord(rulesClass)}`];
  return answered;
}
