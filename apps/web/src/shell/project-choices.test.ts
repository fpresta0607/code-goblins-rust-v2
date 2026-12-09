import test from "node:test";
import assert from "node:assert/strict";
import type { Project, TaskRecord } from "../workspace-api";
import { projectChoices } from "./project-choices.ts";

const project = (id: string, name: string): Project => ({ id, name, cwd: `/projects/${id}`, created_at_ms: 0 });
const quest = (id: string, title: string, parts: Partial<TaskRecord> = {}): TaskRecord => ({
  id,
  project_id: "atlas",
  title,
  state: "implementing",
  worktree: null,
  worktree_project_id: `task-${id}`,
  steps: [],
  repairs_used: 0,
  repairs_by_signature: {},
  freshness_restarts: 0,
  cleanup: "retained",
  created_at_ms: 0,
  updated_at_ms: 0,
  ...parts,
});

test("a quest's worktree is offered under its quest, never as a second project", () => {
  const projects = [project("atlas", "Atlas"), project("studio", "Studio"), project("task-login", "Login timeout fix")];
  assert.deepEqual(projectChoices(projects, [quest("login", "Login timeout fix")]), {
    projects: [
      { id: "atlas", title: "Atlas", detail: "/projects/atlas" },
      { id: "studio", title: "Studio", detail: "/projects/studio" },
    ],
    quests: [{ id: "task-login", title: "Login timeout fix", detail: "Atlas" }],
  });
});

const GONE_CASES: readonly { name: string; task: TaskRecord }[] = [
  { name: "a cancelled quest", task: quest("login", "Login timeout fix", { state: "cancelled" }) },
  { name: "a quest whose worktree was removed", task: quest("login", "Login timeout fix", { cleanup: "removed" }) },
  { name: "a quest whose worktree is not registered yet", task: quest("queued", "Queued quest") },
];

for (const { name, task } of GONE_CASES) {
  test(`${name} offers no worktree`, () => {
    const projects = [project("atlas", "Atlas"), project("task-login", "Login timeout fix")];
    assert.deepEqual(projectChoices(projects, [task]).quests, []);
  });
}

test("nothing registered offers nothing", () => {
  assert.deepEqual(projectChoices([], []), { projects: [], quests: [] });
});
