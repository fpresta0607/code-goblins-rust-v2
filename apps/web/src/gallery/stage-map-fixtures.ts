import type { CheckResult } from "../ui/check-result";
import type { MapStage } from "../ui/stage-node";

const checks = (...results: CheckResult[]): MapStage["checks"] => ({ status: "ready", data: results.map((result) => ({ result })) });

export type StageMapFixture = { detail: string; openStageId: string; rows: readonly (readonly MapStage[])[] };

export const STAGE_MAPS: readonly StageMapFixture[] = [
  {
    detail: "stages that run together",
    openStageId: "test",
    rows: [
      [{ id: "plan", name: "Plan", persona: "planner", state: "done", checks: checks("passed") }],
      [{ id: "build", name: "Build", persona: "builder", state: "done", checks: checks("passed", "passed", "passed") }],
      [
        { id: "review", name: "Review", persona: "reviewer", state: "working", checks: checks("passed", "not_run") },
        { id: "test", name: "Test", persona: "tester", state: "failed", checks: checks("failed", "not_run") },
      ],
    ],
  },
  {
    detail: "waiting and not started",
    openStageId: "build",
    rows: [
      [{ id: "plan", name: "Plan", persona: "planner", state: "done", checks: checks("passed", "passed") }],
      [{ id: "build", name: "Build", persona: "builder", state: "waiting", checks: checks("passed", "not_run", "not_run") }],
      [{ id: "test", name: "Test", persona: "tester", state: "idle", checks: checks() }],
      [{ id: "review", name: "Review", persona: "reviewer", state: "idle", checks: checks("not_run", "not_run") }],
    ],
  },
  {
    detail: "checks not reported",
    openStageId: "test",
    rows: [
      [{ id: "plan", name: "Plan", persona: "planner", state: "done", checks: { status: "unavailable" } }],
      [{ id: "build", name: "Build", persona: "builder", state: "done", checks: { status: "unavailable" } }],
      [{ id: "test", name: "Test", persona: "tester", state: "working", checks: { status: "loading" } }],
      [{ id: "repair", name: "Repair", persona: "builder", state: "idle", checks: { status: "error", message: "The controller did not answer" } }],
    ],
  },
];
