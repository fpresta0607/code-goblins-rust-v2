import test from "node:test";
import assert from "node:assert/strict";
import { ApiError } from "./client.ts";
import {
  canWaitFor,
  isChangedSinceShown,
  isSameGraph,
  movedStage,
  planGraphSchema,
  rolesFor,
  withDependency,
  withNewStage,
  withStage,
  withoutStage,
  type GraphStage,
  type PlanGraph,
} from "./plan-graph.ts";

const stage = (id: string, dependsOn: string[] = [], projectId = "atlas"): GraphStage => ({
  id,
  title: `Stage ${id}`,
  role: "implement",
  depends_on: dependsOn,
  project_id: projectId,
  instruction: `Do ${id}.`,
});
const GRAPH: PlanGraph = { rules: ["Keep it small."], stages: [stage("reproduce"), stage("fix", ["reproduce"]), stage("test", ["fix"], "studio")] };
const idsOf = (graph: PlanGraph) => graph.stages.map((entry) => entry.id);

test("a stage moves one place and stays put at either end", () => {
  assert.deepEqual(idsOf(movedStage(GRAPH, "fix", -1)), ["fix", "reproduce", "test"]);
  assert.deepEqual(idsOf(movedStage(GRAPH, "fix", 1)), ["reproduce", "test", "fix"]);
  assert.equal(movedStage(GRAPH, "reproduce", -1), GRAPH);
  assert.equal(movedStage(GRAPH, "test", 1), GRAPH);
  assert.equal(movedStage(GRAPH, "nothing", 1), GRAPH);
});

test("removing a stage also removes it from what the others wait for", () => {
  const removed = withoutStage(GRAPH, "fix");
  assert.deepEqual(idsOf(removed), ["reproduce", "test"]);
  assert.deepEqual(removed.stages[1].depends_on, []);
  assert.deepEqual(removed.rules, GRAPH.rules);
});

test("a new stage gets an unused name, the last stage's project and waits for the last stage", () => {
  const once = withNewStage(GRAPH);
  const twice = withNewStage(once);
  assert.deepEqual(once.stages.at(-1), { id: "stage-1", title: "", role: "implement", depends_on: ["test"], project_id: "studio", instruction: "" });
  assert.deepEqual(twice.stages.at(-1)?.id, "stage-2");
  assert.deepEqual(twice.stages.at(-1)?.depends_on, ["stage-1"]);
  assert.deepEqual(withNewStage({ rules: [], stages: [] }, "atlas").stages, [
    { id: "stage-1", title: "", role: "implement", depends_on: [], project_id: "atlas", instruction: "" },
  ]);
  assert.equal(withNewStage({ rules: [], stages: [] }).stages.length, 0);
});

test("editing a stage changes only that stage", () => {
  const edited = withStage(GRAPH, "fix", { title: "Fix it", role: "repair" });
  assert.deepEqual(edited.stages[1], { ...GRAPH.stages[1], title: "Fix it", role: "repair" });
  assert.equal(edited.stages[0], GRAPH.stages[0]);
  assert.equal(edited.stages[2], GRAPH.stages[2]);
});

test("a stage waits for another once, and stops waiting when asked", () => {
  const waiting = withDependency(GRAPH, "test", "reproduce", true);
  assert.deepEqual(waiting.stages[2].depends_on, ["fix", "reproduce"]);
  assert.deepEqual(withDependency(waiting, "test", "reproduce", true).stages[2].depends_on, ["fix", "reproduce"]);
  assert.deepEqual(withDependency(waiting, "test", "fix", false).stages[2].depends_on, ["reproduce"]);
});

test("a stage cannot wait for itself or for a stage that already waits for it", () => {
  assert.equal(canWaitFor(GRAPH, "reproduce", "reproduce"), false);
  assert.equal(canWaitFor(GRAPH, "reproduce", "fix"), false);
  assert.equal(canWaitFor(GRAPH, "reproduce", "test"), false);
  assert.equal(canWaitFor(GRAPH, "test", "reproduce"), true);
  assert.equal(canWaitFor(GRAPH, "fix", "reproduce"), true);
});

test("two graphs are the same only when every rule and stage matches in order", () => {
  assert.equal(isSameGraph(GRAPH, structuredClone(GRAPH)), true);
  assert.equal(isSameGraph(GRAPH, movedStage(GRAPH, "fix", 1)), false);
  assert.equal(isSameGraph(GRAPH, { ...GRAPH, rules: [] }), false);
});

test("the roles offered are the five common ones and the stage's own", () => {
  assert.deepEqual(rolesFor("implement"), ["plan", "implement", "verify", "repair", "review"]);
  assert.deepEqual(rolesFor("security_review"), ["plan", "implement", "verify", "repair", "review", "security_review"]);
});

test("the graph the engine serves is read as it is and an unknown role is refused", () => {
  assert.deepEqual(planGraphSchema.parse(GRAPH), GRAPH);
  assert.equal(planGraphSchema.safeParse({ ...GRAPH, stages: [{ ...GRAPH.stages[0], role: "ship" }] }).success, false);
  assert.equal(planGraphSchema.safeParse({ stages: GRAPH.stages }).success, false);
});

test("only a conflict means the plan changed since it was shown", () => {
  assert.equal(isChangedSinceShown(new ApiError("the plan changed since it was shown; read it again", 409)), true);
  assert.equal(isChangedSinceShown(new ApiError("invalid state: the stages wait for each other in a ring", 400)), false);
  assert.equal(isChangedSinceShown(new Error("offline")), false);
});
