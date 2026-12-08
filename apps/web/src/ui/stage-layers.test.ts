import test from "node:test";
import assert from "node:assert/strict";
import { stageLayers } from "./stage-layers.ts";

const stage = (id: string, ...dependsOn: string[]) => ({ id, dependsOn });
const ids = (rows: readonly (readonly { id: string }[])[]) => rows.map((row) => row.map((item) => item.id));

const LAYER_CASES: readonly { name: string; stages: readonly { id: string; dependsOn: readonly string[] }[]; expected: readonly (readonly string[])[] }[] = [
  { name: "no stages", stages: [], expected: [] },
  { name: "stages that each wait for the one before", stages: [stage("plan"), stage("build", "plan"), stage("test", "build")], expected: [["plan"], ["build"], ["test"]] },
  {
    name: "two stages that wait for the same stage, then one that waits for both",
    stages: [stage("plan"), stage("build", "plan"), stage("review", "build"), stage("test", "build"), stage("merge", "review", "test")],
    expected: [["plan"], ["build"], ["review", "test"], ["merge"]],
  },
  { name: "stages that wait for nothing", stages: [stage("research"), stage("audit")], expected: [["research", "audit"]] },
  { name: "a stage below the deepest of the stages it waits for", stages: [stage("a"), stage("b", "a"), stage("c", "a", "b")], expected: [["a"], ["b"], ["c"]] },
];

for (const { name, stages, expected } of LAYER_CASES) {
  test(`stageLayers lays out ${name}`, () => {
    assert.deepEqual(ids(stageLayers(stages)), expected);
  });
}

test("stageLayers keeps each stage whole", () => {
  const stages = [{ id: "plan", dependsOn: [], name: "Plan" }];
  assert.equal(stageLayers(stages)[0][0], stages[0]);
});
