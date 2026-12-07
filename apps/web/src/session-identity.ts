import type { GoblinRole } from "./GoblinArt";
import type { Chat, CeoBinding, Project } from "./workspace-api";

export type CrewRole = GoblinRole | "neutral";
export const ROLE_LABEL: Record<CrewRole, string> = {
  ceo: "CEO", planner: "Planner", builder: "Builder", reviewer: "Reviewer",
  tester: "Tester", finisher: "Finisher", neutral: "Goblin",
};
const stageRole: Record<string, CrewRole> = {
  plan: "planner", implement: "builder", repair: "builder",
  review: "reviewer", verify: "tester", finish: "finisher",
};

/** Identity comes from controller bindings, never a provider or title guess. */
export function roleForChat(id: string, ceo: CeoBinding | null, tasks: readonly { steps: readonly {kind:string;chat_id?:string|null}[] }[]): CrewRole {
  if (ceo?.chat_id === id) return "ceo";
  const roles = new Set<CrewRole>();
  for (const task of tasks) for (const step of task.steps) {
    if (step.chat_id === id) roles.add(stageRole[step.kind] || "neutral");
  }
  return roles.size === 1 ? [...roles][0] : "neutral";
}

/** Navigate only to the exact registered cwd, not a guessed parent project. */
export function projectForChat(chat: Chat, projects: Project[]): Project | undefined {
  const candidates = projects.filter(project => project.cwd === chat.cwd);
  return candidates.length === 1 ? candidates[0] : undefined;
}

export function sessionActivity(chat: Chat, fresh: boolean): string {
  if (!fresh) return "Unavailable";
  const current = chat.turns.find(turn => ["queued", "running", "cancelling", "uncertain"].includes(turn.state));
  const terminal = chat.takeovers?.find(item => ["queued", "running", "cancelling", "uncertain"].includes(item.state));
  const state = current?.state || terminal?.state;
  if (state === "running") return terminal ? "Terminal active" : "Working";
  if (state === "queued") return "Queued";
  if (state === "cancelling") return "Stopping";
  if (state === "uncertain") return "Needs inspection";
  const last = chat.turns.at(-1);
  if (last?.state === "failed") return "Failed";
  if (last?.state === "cancelled") return "Cancelled";
  if (chat.message_queue?.some(item => item.state === "pending")) return "Messages queued";
  return "Idle";
}

export function providerLabel(kind: Chat["kind"]): string {
  return { claude_code: "Claude Code", codex: "Codex", pi: "Pi", acp: "ACP" }[kind] || "Agent";
}
