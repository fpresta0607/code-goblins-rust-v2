import assert from "node:assert/strict";
import test from "node:test";
import { MODEL_STATES, REASON_CODES, readDecisions, TASK_CLASSES, type Decision } from "../decision-model-api.ts";
import DECISIONS from "../gallery/decision-model-decisions.json" with { type: "json" };
import { CLASS_WORDS, decisionLine, reasonName, REASON_WORDS, STATE_WORDS } from "./decision-reasons.ts";
import type { Phrase } from "./phrase.ts";

const [ANSWERED, ABSTAINED, NOT_ASKED, FAILED] = readDecisions(DECISIONS);

test("every reason, class and state the engine names has its words", () => {
  assert.deepEqual(Object.keys(REASON_WORDS).sort(), [...REASON_CODES].sort());
  assert.deepEqual(Object.keys(CLASS_WORDS).sort(), [...TASK_CLASSES].sort());
  assert.deepEqual(Object.keys(STATE_WORDS).sort(), [...MODEL_STATES].sort());
});

test("no two reasons share their words", () => {
  const words = Object.values(REASON_WORDS);
  assert.equal(new Set(words).size, words.length);
});

test("a reason is named with a capital", () => {
  assert.equal(reasonName("rate_limited"), "Rate limited");
});

const LINES: readonly (readonly [string, Decision, Phrase])[] = [
  ["an answer that changed the class", ANSWERED, ["Answered ", { name: "debug" }, ", rules said build"]],
  ["an answer below the floor", ABSTAINED, ["Unsure, below its confidence floor"]],
  ["a call never made", NOT_ASKED, ["Not asked, project not granted"]],
  ["a call that timed out", FAILED, ["Failed, timed out"]],
  ["an answer the rules kept", { ...ANSWERED, proposed: "mechanical", class: "debug", rules_class: "debug", effect: "kept_rules" }, ["Answered ", { name: "mechanical" }, ", kept debug"]],
  ["an answer that agreed", { ...ANSWERED, proposed: "build", class: "build" }, ["Answered ", { name: "build" }]],
  ["a triage answer", { ...FAILED, outcome: "answered", reason: "answered", proposed: "duplicate" }, ["Answered ", { name: "duplicate" }]],
  ["an answer with no proposal", { ...ANSWERED, proposed: undefined, class: undefined, rules_class: undefined }, ["Answered"]],
  ["an uncertain call", { ...FAILED, outcome: "uncertain", reason: "previous_call_uncertain" }, ["Uncertain, an earlier call is uncertain"]],
];

for (const [name, decision, line] of LINES) {
  test(`${name} draws what the provider wrote as a name`, () => {
    assert.deepEqual(decisionLine(decision), line);
  });
}
