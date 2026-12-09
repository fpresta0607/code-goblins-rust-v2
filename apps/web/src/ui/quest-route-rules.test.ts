import assert from "node:assert/strict";
import test from "node:test";
import { readQuestRoute, type QuestRoute } from "../decision-model-api.ts";
import ROUTE from "../gallery/quest-route.json" with { type: "json" };
import { classLine, questRouteView, routeDecisionLine, stageView } from "./quest-route-rules.ts";

const ROUTED = readQuestRoute(ROUTE, "task-17");
const [PLAN, REVIEW] = ROUTED.stages;
const DECISION = ROUTED.decision;
if (DECISION === undefined) throw new Error("the route fixture carries its decision");
const RULES_ONLY: QuestRoute = { ...ROUTED, class: "build", class_by: "rules", decision: { ...DECISION, outcome: "not_asked", reason: "not_granted", model: null } };

const CLASS_LINES: readonly (readonly [string, QuestRoute, { name: string; detail: string }])[] = [
  ["classed by the decision model against the rules", ROUTED, { name: "Debug", detail: "by the decision model, rules said build" }],
  ["classed by the rules", RULES_ONLY, { name: "Build", detail: "by the rules" }],
  ["classed by the playbook", { ...ROUTED, class: "security", class_by: "playbook" }, { name: "Security", detail: "by the playbook, rules said build" }],
  ["classed by the decision model in agreement", { ...ROUTED, class: "build" }, { name: "Build", detail: "by the decision model" }],
];

for (const [name, route, expected] of CLASS_LINES) {
  test(`a route ${name} says who classed it`, () => {
    assert.deepEqual(classLine(route), expected);
  });
}

const DECISION_LINES: readonly (readonly [string, QuestRoute, string | null])[] = [
  ["a class changed with lane and tier unchanged", ROUTED, "changed build to debug, lane and tier unchanged"],
  ["a call never made", RULES_ONLY, "not asked, project not granted"],
  ["an answer below the floor", { ...RULES_ONLY, decision: { ...DECISION, outcome: "abstained", reason: "below_floor" } }, "unsure, below its confidence floor"],
  ["a call that failed", { ...RULES_ONLY, decision: { ...DECISION, outcome: "failed", reason: "rate_limited" } }, "failed, rate limited"],
  [
    "a tier the decision model raised",
    { ...ROUTED, class: "security", decision: { ...DECISION, effect: "raised" }, tier_raises: [{ from: "standard", to: "critical", by: "decision_model", reason: "the security class asks for critical checking at least" }] },
    "changed build to security, raised standard checking to critical",
  ],
  ["a raise named only by its effect", { ...ROUTED, decision: { ...DECISION, effect: "raised" } }, "changed build to debug, raised the tier"],
  ["a lane lowered", { ...ROUTED, class: "mechanical", decision: { ...DECISION, effect: "lane_down" } }, "changed build to mechanical, lowered the lane"],
  ["the rules kept", { ...ROUTED, class: "build", class_by: "rules", decision: { ...DECISION, effect: "kept_rules" } }, "kept the rules' class"],
  ["an answer with no effect recorded", { ...ROUTED, class: "build", decision: { ...DECISION, effect: undefined } }, "agreed with the rules"],
  ["no decision at all", { ...ROUTED, decision: undefined }, null],
];

for (const [name, route, detail] of DECISION_LINES) {
  test(`the decision model's part reads for ${name}`, () => {
    assert.deepEqual(routeDecisionLine(route), detail === null ? null : { name: "Decision model", detail });
  });
}

test("a stage names its lane, model and effort, its fallback, its reason and what is not known", () => {
  const view = stageView(PLAN);
  assert.equal(view.name, "Plan");
  assert.deepEqual(view.detail, [{ name: "build" }, " lane, ", { name: "lead-model" }, ", high effort"]);
  assert.deepEqual(view.agent, { name: PLAN.agent });
  assert.deepEqual(view.fallback, ["then ", { name: "alternate" }, " and ", { name: "deep" }]);
  assert.equal(view.reason, PLAN.reason);
  assert.deepEqual(view.unknown, ["Not known for ", { name: "lead-model" }, ": coding, reasoning, and speed"]);
  assert.deepEqual(view.radar?.fit, [null, null, null, 0.965, 0.256, 1]);
  assert.deepEqual(view.radar?.need, [0.7, 0.7, 0.4, 0.4, 0.6, 0.8]);
  assert.match(view.radar?.label ?? "", /^What Plan needs against lead-model: coding needs 0\.7, model not known; .*tools needs 0\.8, model 1$/);
});

test("a stage routed to another lane than it wanted says so, and one with too few needs for a radar lists them", () => {
  const view = stageView(REVIEW);
  assert.equal(view.name, "Review");
  assert.deepEqual(view.detail, [{ name: "alternate" }, " lane for ", { name: "verify" }, ", ", { name: "review-model" }]);
  assert.deepEqual(view.fallback, ["no fallback"]);
  assert.equal(view.radar, null);
  assert.equal(view.needs, "coding needs 0.7, model not known");
});

test("a stage with an empty reason shows none, and one with every need known has nothing unknown", () => {
  const view = stageView({ ...PLAN, reason: "", needs: PLAN.needs.map((need) => ({ ...need, model: 0.5 })) });
  assert.equal(view.reason, null);
  assert.equal(view.unknown, null);
});

test("each stage has its own name", () => {
  assert.deepEqual(
    (["plan", "implement", "repair", "review"] as const).map((stage) => stageView({ ...PLAN, stage }).name),
    ["Plan", "Build", "Repair", "Review"],
  );
});

test("a route without a policy has no stages", () => {
  assert.deepEqual(questRouteView({ ...ROUTED, stages: [] }).stages, []);
});
