import { z } from "zod";
import { ApiError } from "./client.ts";

const COMMON_ROLES = ["plan", "implement", "verify", "repair", "review"] as const;
export const STAGE_ROLES = [...COMMON_ROLES, "product_test", "security_review", "adversarial_test"] as const;
export type StageRole = (typeof STAGE_ROLES)[number];

export const ROLE_NAMES: Readonly<Record<StageRole, string>> = {
  plan: "Plan",
  implement: "Implement",
  verify: "Verify",
  repair: "Repair",
  review: "Review",
  product_test: "Product test",
  security_review: "Security review",
  adversarial_test: "Adversarial test",
};

export const ROLE_PERSONAS: Readonly<Record<StageRole, string>> = {
  plan: "planner",
  implement: "builder",
  verify: "tester",
  repair: "debugger",
  review: "reviewer",
  product_test: "tester",
  security_review: "reviewer",
  adversarial_test: "tester",
};

export const PLAYBOOK_NAME_MAX_BYTES = 128;
export const CHANGED_AND_READ_AGAIN = "This plan changed and was read again";

const stageSchema = z.object({
  id: z.string().min(1),
  title: z.string(),
  role: z.enum(STAGE_ROLES),
  depends_on: z.array(z.string()),
  project_id: z.string().min(1),
  instruction: z.string(),
});

export const planGraphSchema = z.object({ rules: z.array(z.string()), stages: z.array(stageSchema) });
export type PlanGraph = z.infer<typeof planGraphSchema>;
export type GraphStage = PlanGraph["stages"][number];
export type PlanEditDraft = { graph: PlanGraph | null; playbookName: string | null };

export function rolesFor(role: StageRole): readonly StageRole[] {
  return (COMMON_ROLES as readonly StageRole[]).includes(role) ? COMMON_ROLES : [...COMMON_ROLES, role];
}

export function movedStage(graph: PlanGraph, id: string, by: -1 | 1): PlanGraph {
  const from = graph.stages.findIndex((stage) => stage.id === id);
  const to = from + by;
  if (from < 0 || to < 0 || to >= graph.stages.length) return graph;
  const stages = [...graph.stages];
  [stages[from], stages[to]] = [stages[to], stages[from]];
  return { ...graph, stages };
}

export function withoutStage(graph: PlanGraph, id: string): PlanGraph {
  return {
    ...graph,
    stages: graph.stages
      .filter((stage) => stage.id !== id)
      .map((stage) => (stage.depends_on.includes(id) ? { ...stage, depends_on: stage.depends_on.filter((dependency) => dependency !== id) } : stage)),
  };
}

export function withNewStage(graph: PlanGraph, projectId?: string): PlanGraph {
  const last = graph.stages.at(-1);
  const project = last?.project_id ?? projectId;
  if (!project) return graph;
  let number = 1;
  while (graph.stages.some((stage) => stage.id === `stage-${number}`)) number += 1;
  return { ...graph, stages: [...graph.stages, { id: `stage-${number}`, title: "", role: "implement", depends_on: last ? [last.id] : [], project_id: project, instruction: "" }] };
}

export function withStage(graph: PlanGraph, id: string, change: Partial<Omit<GraphStage, "id">>): PlanGraph {
  return { ...graph, stages: graph.stages.map((stage) => (stage.id === id ? { ...stage, ...change } : stage)) };
}

export function withDependency(graph: PlanGraph, id: string, dependencyId: string, isWaiting: boolean): PlanGraph {
  return {
    ...graph,
    stages: graph.stages.map((stage) => {
      if (stage.id !== id) return stage;
      const others = stage.depends_on.filter((dependency) => dependency !== dependencyId);
      return { ...stage, depends_on: isWaiting ? [...others, dependencyId] : others };
    }),
  };
}

export function canWaitFor(graph: PlanGraph, id: string, dependencyId: string): boolean {
  const seen = new Set<string>();
  const pending = [dependencyId];
  while (pending.length > 0) {
    const current = pending.pop() as string;
    if (current === id) return false;
    if (seen.has(current)) continue;
    seen.add(current);
    pending.push(...(graph.stages.find((stage) => stage.id === current)?.depends_on ?? []));
  }
  return true;
}

export function isSameGraph(left: PlanGraph, right: PlanGraph): boolean {
  return JSON.stringify(left) === JSON.stringify(right);
}

export function isChangedSinceShown(error: unknown): boolean {
  return error instanceof ApiError && error.status === 409;
}
