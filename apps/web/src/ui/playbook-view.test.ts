import test from "node:test";
import assert from "node:assert/strict";
import { PLAYBOOKS } from "../gallery/settings-fixtures.ts";
import { playbookDetail, playbookPersonas } from "./playbook-view.ts";

test("playbookPersonas draws each stage as the goblin of its role", () => {
  assert.deepEqual(playbookPersonas(PLAYBOOKS[1]), ["builder", "builder", "reviewer", "tester"]);
  assert.deepEqual(playbookPersonas(PLAYBOOKS[3]), ["reviewer", "reviewer", "planner"]);
});

test("playbookDetail counts the stages and names the checking tier", () => {
  assert.equal(playbookDetail(PLAYBOOKS[0]), "5 stages, deep checking");
  assert.equal(playbookDetail({ ...PLAYBOOKS[3], stages: PLAYBOOKS[3].stages.slice(0, 1) }), "1 stage, critical checking");
});
