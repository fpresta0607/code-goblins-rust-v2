import { roleForStage, ROLE_LABEL } from "../session-identity.ts";
import type { CheckingTier, GateReceipt, QuestCheck, QuestChecks, QuestPlan } from "../settings-api.ts";
import { RESULT_WORDS, type CheckResult } from "../ui/check-result.ts";
import type { GoblinState } from "../ui/goblin-art.ts";
import { ready, type Loadable } from "../ui/loadable.ts";
import type { QuestCheckView, QuestDetailView } from "../ui/quests/quest-types.ts";
import { stageLayers } from "../ui/stage-layers.ts";
import type { Project, TaskRecord } from "../workspace-api";
import { isQuestInPlay, personaForRole, questMember, type CrewMember, type CrewSources } from "./crew-model.ts";

type Step = TaskRecord["steps"][number];
type PlanNode = QuestPlan["runs"][number]["nodes"][number];
type Checks = Loadable<readonly QuestCheckView[]>;

const COMMIT_LENGTH = 7;
const GATE_CHECK_NAME = "Project checks";
const ENGINE = "Engine";
const STAGE_NAMES: Readonly<Record<string, string>> = { plan: "Plan", implement: "Build", verify: "Test", repair: "Repair", review: "Review" };
const STEP_STATES: Readonly<Record<string, GoblinState>> = { running: "working", completed: "done", failed: "failed", uncertain: "waiting" };
const WAITING_PHASES: readonly PlanNode["phase"][] = ["pending", "dispatching", "uncertain"];
const TIER_NAMES: Readonly<Record<CheckingTier, string>> = { mechanical: "Mechanical", standard: "Standard", deep: "Deep", critical: "Critical" };
const GATE_RESULTS: Readonly<Record<GateReceipt["status"], CheckResult>> = {
  dispatching: "not_run",
  queued: "not_run",
  running: "not_run",
  passed: "passed",
  failed: "failed",
  stale: "not_run",
  cancelling: "not_run",
  cancelled: "not_run",
  uncertain: "not_run",
};

function stageState(step: Step, sources: Pick<CrewSources, "isFresh" | "waitingChatIds">): GoblinState {
  if (!sources.isFresh) return "idle";
  if (step.chat_id && sources.waitingChatIds.includes(step.chat_id)) return "waiting";
  return STEP_STATES[step.state] ?? "idle";
}

function goblinName(task: TaskRecord, stepId: string): string {
  const step = task.steps.find((candidate) => candidate.id === stepId);
  return ROLE_LABEL[step ? roleForStage(step.kind) : "neutral"];
}

function reportedCheck(check: QuestCheck, task: TaskRecord): QuestCheckView {
  const ranBy = check.ran_by.kind === "engine" ? ENGINE : goblinName(task, check.ran_by.step_id);
  const shown = { id: check.id, name: check.name, resultText: check.summary ?? RESULT_WORDS[check.result], ranBy };
  if (check.result === "not_run") return { ...shown, result: check.result, commit: null, evidence: null };
  const { evidence } = check;
  return {
    ...shown,
    result: check.result,
    commit: check.commit.slice(0, COMMIT_LENGTH),
    evidence: {
      command: evidence.command?.join(" ") ?? null,
      output: evidence.output?.split("\n") ?? [],
      findings: evidence.findings,
      facts: [{ label: "Receipt", value: evidence.receipt_id }],
    },
  };
}

function gateCheck(receipt: GateReceipt): QuestCheckView {
  const result = GATE_RESULTS[receipt.status];
  const shown = { id: receipt.id, name: GATE_CHECK_NAME, result, resultText: RESULT_WORDS[result], ranBy: ENGINE };
  if (result === "not_run") return { ...shown, commit: null, evidence: null };
  return {
    ...shown,
    commit: receipt.head?.slice(0, COMMIT_LENGTH) ?? null,
    evidence: {
      command: receipt.command.join(" "),
      output: receipt.error ? [receipt.error] : [],
      findings: [],
      facts: [
        { label: "Receipt", value: receipt.id },
        ...(receipt.verified_fingerprint ? [{ label: "Tree", value: receipt.verified_fingerprint }] : []),
        { label: "Environment", value: receipt.environment_digest },
      ],
    },
  };
}

function stageChecks(step: Step, task: TaskRecord, checks: Loadable<QuestChecks>, receipts: Loadable<readonly GateReceipt[]>): Checks {
  if (checks.status === "ready") {
    const reported = checks.data.stages.find((stage) => stage.step_id === step.id);
    return ready(reported ? reported.checks.map((check) => reportedCheck(check, task)) : []);
  }
  if (checks.status !== "unavailable" || !step.gate_id) return checks;
  if (receipts.status !== "ready") return receipts;
  const receipt = receipts.data.find((gate) => gate.id === step.gate_id);
  return receipt ? ready([gateCheck(receipt)]) : { status: "loading" };
}

export function questDetail(
  task: TaskRecord,
  checks: Loadable<QuestChecks>,
  receipts: Loadable<readonly GateReceipt[]>,
  sources: Pick<CrewSources, "isFresh" | "waitingChatIds">,
): QuestDetailView {
  const report = checks.status === "ready" ? checks.data : null;
  const stages = task.steps.map((step, index) => {
    const previous = task.steps[index - 1];
    return {
      id: step.id,
      dependsOn: report?.stages.find((stage) => stage.step_id === step.id)?.depends_on ?? (previous ? [previous.id] : []),
      name: STAGE_NAMES[step.kind] ?? step.kind,
      persona: personaForRole(roleForStage(step.kind)),
      state: stageState(step, sources),
      checks: stageChecks(step, task, checks, receipts),
    };
  });
  return { title: task.title, tier: report ? `${TIER_NAMES[report.tier]} checking` : null, rows: stageLayers(stages) };
}

export type QuestRow = { id: string; projectId: string; task: TaskRecord | null; member: CrewMember; waitingReason: string | null };

function plannedMember(node: PlanNode, sources: CrewSources): CrewMember {
  return {
    id: `quest:${node.task_id}`,
    chatId: null,
    questId: node.task_id,
    persona: personaForRole("neutral"),
    state: "idle",
    title: node.title,
    roleName: ROLE_LABEL.neutral,
    repository: sources.projects.find((project) => project.id === node.project_id)?.name ?? null,
    harness: null,
  };
}

export function questList(sources: CrewSources, plans: readonly QuestPlan[]): QuestRow[] {
  const started = sources.tasks
    .filter(isQuestInPlay)
    .sort((a, b) => b.created_at_ms - a.created_at_ms || a.id.localeCompare(b.id))
    .map((task) => ({ id: task.id, projectId: task.project_id, task, member: questMember(task, sources), waitingReason: task.waiting_reason ?? null }));
  const taskIds = new Set(sources.tasks.map((task) => task.id));
  const planned = plans
    .flatMap((plan) => plan.runs.at(-1)?.nodes ?? [])
    .filter((node) => WAITING_PHASES.includes(node.phase) && !taskIds.has(node.task_id))
    .map((node) => ({ id: node.task_id, projectId: node.project_id, task: null, member: plannedMember(node, sources), waitingReason: node.reason }));
  return [...started, ...planned];
}

export function questProjects(projectIds: readonly string[], projects: readonly Project[]): { id: string; name: string }[] {
  return [...new Set(projectIds)].map((id) => ({ id, name: projects.find((project) => project.id === id)?.name ?? id }));
}
