import type { QuestRoute, StageRoute } from "../decision-model-api.ts";
import { classWord, lowerClassWord, outcomeWord, reasonWords } from "./decision-reasons.ts";
import { namesPhrase, type Name, type Phrase } from "./phrase.ts";

const STAGE_NAMES: Readonly<Record<StageRoute["stage"], string>> = { plan: "Plan", implement: "Build", repair: "Repair", review: "Review" };
const CLASSED_BY: Readonly<Record<QuestRoute["class_by"], string>> = { rules: "by the rules", decision_model: "by the decision model", playbook: "by the playbook" };
const MINIMUM_RADAR_AXES = 3;
const LIST = new Intl.ListFormat("en", { style: "long", type: "conjunction" });

export type RouteLine = { name: string; detail: string };

export type StageRouteView = {
  id: StageRoute["stage"];
  name: string;
  detail: Phrase;
  model: string;
  agent: Name;
  fallback: Phrase;
  reason: string | null;
  radar: { label: string; axes: readonly string[]; need: readonly number[]; fit: readonly (number | null)[] } | null;
  needs: string;
  unknown: Phrase | null;
};

export type QuestRouteView = { classLine: RouteLine; decisionLine: RouteLine | null; stages: readonly StageRouteView[] };

export function classLine(route: QuestRoute): RouteLine {
  const by = CLASSED_BY[route.class_by];
  return { name: classWord(route.class), detail: route.class === route.rules_class ? by : `${by}, rules said ${lowerClassWord(route.rules_class)}` };
}

export function routeDecisionLine(route: QuestRoute): RouteLine | null {
  const { decision } = route;
  if (decision === undefined) return null;
  if (decision.outcome !== "answered") return { name: "Decision model", detail: `${outcomeWord(decision.outcome).toLowerCase()}, ${reasonWords(decision.reason)}` };
  const changes: string[] = [];
  if (route.class_by === "decision_model" && route.class !== route.rules_class) changes.push(`changed ${lowerClassWord(route.rules_class)} to ${lowerClassWord(route.class)}`);
  const raise = route.tier_raises.filter((candidate) => candidate.by === "decision_model").at(-1);
  if (raise) changes.push(`raised ${raise.from} checking to ${raise.to}`);
  if (decision.effect === "raised" && !raise) changes.push("raised the tier");
  if (decision.effect === "lane_down") changes.push("lowered the lane");
  if (decision.effect === "kept_rules") changes.push("kept the rules' class");
  if (decision.effect === "same") changes.push("lane and tier unchanged");
  return { name: "Decision model", detail: changes.length > 0 ? changes.join(", ") : "agreed with the rules" };
}

function share(value: number): string {
  return String(Math.round(value * 100) / 100);
}

export function stageView(stage: StageRoute): StageRouteView {
  const name = STAGE_NAMES[stage.stage];
  const lane: Phrase = stage.lane === stage.lane_wanted ? [{ name: stage.lane }, " lane, "] : [{ name: stage.lane }, " lane for ", { name: stage.lane_wanted }, ", "];
  const unknown = stage.needs.filter((need) => need.model === null).map((need) => need.axis);
  const needs = stage.needs.map((need) => `${need.axis} needs ${share(need.need)}, model ${need.model === null ? "not known" : share(need.model)}`).join("; ");
  return {
    id: stage.stage,
    name,
    detail: [...lane, { name: stage.model }, ...(stage.effort === undefined ? [] : [`, ${stage.effort} effort`])],
    model: stage.model,
    agent: { name: stage.agent },
    fallback: stage.fallback.length > 0 ? ["then ", ...namesPhrase(stage.fallback.map((fallback) => ({ name: fallback })))] : ["no fallback"],
    reason: stage.reason === "" ? null : stage.reason,
    radar:
      stage.needs.length < MINIMUM_RADAR_AXES
        ? null
        : { label: `What ${name} needs against ${stage.model}: ${needs}`, axes: stage.needs.map((need) => need.axis), need: stage.needs.map((need) => need.need), fit: stage.needs.map((need) => need.model) },
    needs,
    unknown: unknown.length > 0 ? ["Not known for ", { name: stage.model }, `: ${LIST.format(unknown)}`] : null,
  };
}

export function questRouteView(route: QuestRoute): QuestRouteView {
  return { classLine: classLine(route), decisionLine: routeDecisionLine(route), stages: route.stages.map(stageView) };
}
