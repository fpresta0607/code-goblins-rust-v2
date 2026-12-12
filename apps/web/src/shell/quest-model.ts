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
type StageKinds = ReadonlyMap<string, string>;
type StageGoblins = ReadonlyMap<string, string>;
type Checks = Loadable<readonly QuestCheckView[]>;

const COMMIT_LENGTH = 7;
const GATE_CHECK_NAME = "Project checks";
const ENGINE = "the engine";
const STAGE_NAMES: Readonly<Record<string, string>> = { plan: "Plan", implement: "Build", verify: "Test", repair: "Repair", review: "Review", product_test: "Product test", security_review: "Security review", adversarial_test: "Adversarial test" };
const REACHED_STATES: readonly string[] = ["running", "completed", "failed", "uncertain"];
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

function goblinName(kinds: StageKinds, goblins: StageGoblins, stepId: string): string {
  const name = goblins.get(stepId);
  if (name) return name;
  const kind = kinds.get(stepId);
  const role = kind ? roleForStage(kind) : "neutral";
  return role === "neutral" ? "a goblin" : `the ${ROLE_LABEL[role].toLowerCase()}`;
}

function goblinWithRole(name: string | undefined, kind: string): string | undefined {
  const role = roleForStage(kind);
  if (!name || role === "neutral") return name;
  return `${name} the ${ROLE_LABEL[role].toLowerCase()}`;
}

function byline(ranBy: string, commit: string | null | undefined): string {
  return commit ? `Run by ${ranBy} on commit ${commit.slice(0, COMMIT_LENGTH)}` : `Run by ${ranBy}`;
}

function runOrder(checks: readonly QuestCheck[]): QuestCheck[] {
  return [...checks.filter((check) => check.result !== "not_run"), ...checks.filter((check) => check.result === "not_run")];
}

function reportedCheck(check: QuestCheck, kinds: StageKinds, goblins: StageGoblins): QuestCheckView {
  const shown = { id: check.id, name: check.name, resultText: check.summary ?? RESULT_WORDS[check.result] };
  const ranBy = check.ran_by.kind === "engine" ? ENGINE : goblinName(kinds, goblins, check.ran_by.step_id);
  if (check.result === "not_run") return { ...shown, result: check.result, byline: `To be run by ${ranBy}`, evidence: null };
  const { evidence } = check;
  return {
    ...shown,
    result: check.result,
    byline: byline(ranBy, check.commit),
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
  const shown = { id: receipt.id, name: GATE_CHECK_NAME, result, resultText: RESULT_WORDS[result] };
  if (result === "not_run") return { ...shown, byline: `To be run by ${ENGINE}`, evidence: null };
  return {
    ...shown,
    byline: byline(ENGINE, receipt.head),
    evidence: {
      command: receipt.command.join(" "),
      output: receipt.error ? [receipt.error] : [],
      findings: [],
      facts: [
        { label: "Receipt", value: receipt.id },
        ...(receipt.verified_fingerprint ? [{ label: "Snapshot", value: receipt.verified_fingerprint }] : []),
        { label: "Environment", value: receipt.environment_digest },
      ],
    },
  };
}

function stageChecks(step: Step, kinds: StageKinds, goblins: StageGoblins, checks: Loadable<QuestChecks>, receipts: Loadable<readonly GateReceipt[]>): Checks {
  if (checks.status === "ready") {
    const reported = checks.data.stages.find((stage) => stage.step_id === step.id);
    return ready(reported ? runOrder(reported.checks).map((check) => reportedCheck(check, kinds, goblins)) : []);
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
  sources: Pick<CrewSources, "isFresh" | "waitingChatIds" | "chats">,
): QuestDetailView {
  const report = checks.status === "ready" ? checks.data : null;
  const kinds: StageKinds = new Map([...(report?.stages ?? []).map((stage) => [stage.step_id, stage.kind] as const), ...task.steps.map((step) => [step.id, step.kind] as const)]);
  const goblins: StageGoblins = new Map(
    task.steps.flatMap((step) => {
      const name = sources.chats.find((chat) => chat.id === step.chat_id)?.name;
      return name ? [[step.id, name] as const] : [];
    }),
  );
  const started = task.steps.map((step, index) => {
    const previous = task.steps[index - 1];
    return {
      id: step.id,
      dependsOn: report?.stages.find((stage) => stage.step_id === step.id)?.depends_on ?? (previous ? [previous.id] : []),
      name: STAGE_NAMES[step.kind] ?? step.kind,
      persona: personaForRole(roleForStage(step.kind)),
      goblin: goblinWithRole(goblins.get(step.id), step.kind),
      state: stageState(step, sources),
      isReached: REACHED_STATES.includes(step.state),
      checks: stageChecks(step, kinds, goblins, checks, receipts),
    };
  });
  const planned = (report?.stages ?? [])
    .filter((stage) => !task.steps.some((step) => step.id === stage.step_id))
    .map((stage) => ({
      id: stage.step_id,
      dependsOn: stage.depends_on,
      name: STAGE_NAMES[stage.kind],
      persona: personaForRole(roleForStage(stage.kind)),
      state: "idle" as const,
      isReached: false,
      checks: ready(runOrder(stage.checks).map((check) => reportedCheck(check, kinds, goblins))),
    }));
  const skipped = (report?.skipped ?? []).map((skip) => `${STAGE_NAMES[skip.stage] ?? skip.stage} skipped: ${skip.reason}`);
  const tier = report?.tier ? [`${TIER_NAMES[report.tier]} checking`, ...skipped].join(". ") : (report?.tier_note ?? null);
  return { title: task.title, tier, acceptanceChecks: report?.acceptance_checks, rows: stageLayers([...started, ...planned]) };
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
    goblinName: null,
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

export type QuestGroup = { projectId: string | null; projectName: string | null; quests: QuestRow[] };

export function questGroups(quests: readonly QuestRow[], projects: readonly Project[]): QuestGroup[] {
  const named: QuestGroup[] = [];
  const unnamed: QuestRow[] = [];
  for (const quest of quests) {
    const project = projects.find((candidate) => candidate.id === quest.projectId);
    if (!project) {
      unnamed.push(quest);
      continue;
    }
    const group = named.find((candidate) => candidate.projectId === project.id);
    if (group) group.quests.push(quest);
    else named.push({ projectId: project.id, projectName: project.name, quests: [quest] });
  }
  return unnamed.length > 0 ? [...named, { projectId: null, projectName: null, quests: unnamed }] : named;
}
