import type { CheckResult } from "../ui/check-result";
import type { MapStage } from "../ui/stage-node";

const checks = (...results: CheckResult[]): MapStage["checks"] => ({ status: "ready", data: results.map((result) => ({ result })) });

export type StageMapFixture = { detail: string; openStageId: string; rows: readonly (readonly MapStage[])[] };

export const LIVE_STAGE_MAP: StageMapFixture = {
  detail: "stages that run together",
  openStageId: "test",
  rows: [
    [{ id: "plan", name: "Plan", persona: "planner", state: "done", isReached: true, checks: checks("passed") }],
    [{ id: "build", name: "Build", persona: "builder", state: "done", isReached: true, checks: checks("passed", "passed", "passed") }],
    [
      { id: "review", name: "Review", persona: "reviewer", state: "working", isReached: true, checks: checks("passed", "not_run") },
      { id: "test", name: "Test", persona: "tester", state: "failed", isReached: true, checks: checks("failed", "not_run") },
    ],
    [{ id: "finish", name: "Finish", persona: "finisher", state: "idle", isReached: false, checks: checks("not_run") }],
  ],
};

export const STAGE_MAPS: readonly StageMapFixture[] = [
  LIVE_STAGE_MAP,
  {
    detail: "waiting and not started",
    openStageId: "build",
    rows: [
      [{ id: "plan", name: "Plan", persona: "planner", state: "done", isReached: true, checks: checks("passed", "passed") }],
      [{ id: "build", name: "Build", persona: "builder", state: "waiting", isReached: true, checks: checks("passed", "not_run", "not_run") }],
      [{ id: "test", name: "Test", persona: "tester", state: "idle", isReached: false, checks: checks() }],
      [{ id: "review", name: "Review", persona: "reviewer", state: "idle", isReached: false, checks: checks("not_run", "not_run") }],
    ],
  },
  {
    detail: "checks not reported",
    openStageId: "test",
    rows: [
      [{ id: "plan", name: "Plan", persona: "planner", state: "done", isReached: true, checks: { status: "unavailable" } }],
      [{ id: "build", name: "Build", persona: "builder", state: "done", isReached: true, checks: { status: "unavailable" } }],
      [{ id: "test", name: "Test", persona: "tester", state: "working", isReached: true, checks: { status: "loading" } }],
      [{ id: "repair", name: "Repair", persona: "builder", state: "idle", isReached: false, checks: { status: "error", message: "The controller did not answer" } }],
    ],
  },
];
