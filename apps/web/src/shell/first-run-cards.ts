import type { AgentOverview, InstalledAgent } from "../settings-api.ts";
import type { AgentStatus } from "../ui/agent-status.ts";
import type { SetupAgent } from "../ui/cards/setup-agents-card";
import type { CeoChoice } from "../ui/cards/setup-ceo-card";
import type { CeoBinding, ChatTurn } from "../workspace-api";

export type FirstRunStep = "agents" | "projects" | "ceo";

const INSTALLED_STATUS: Readonly<Record<InstalledAgent["state"], AgentStatus>> = {
  ready: "signed-in",
  needs_sign_in: "found",
  installed: "installed",
  failed: "failed",
};

function withReason(row: Omit<SetupAgent, "reason">, reason: string | null | undefined): SetupAgent {
  const words = reason?.trim();
  return words ? { ...row, reason: words } : row;
}

export function setupAgents(overview: AgentOverview): SetupAgent[] {
  const installed = overview.agents.map((agent) =>
    withReason(
      { id: agent.id, name: agent.name, harness: agent.id, status: agent.sign_in ? "signing-in" : INSTALLED_STATUS[agent.state] },
      agent.state === "failed" ? agent.reason?.message : null,
    ),
  );
  const available = overview.available.map((agent) => {
    const row = { id: agent.id, name: agent.name, harness: agent.id };
    if (!agent.installable) return withReason({ ...row, status: "unavailable" }, agent.unavailable_reason);
    if (agent.state === "failed") return withReason({ ...row, status: "install-failed" }, agent.reason?.message);
    return withReason({ ...row, status: "missing" }, null);
  });
  return [...installed, ...available];
}

export function folderProject(path: string): { name: string; cwd: string } | null {
  const cwd = path.trim();
  if (!cwd.startsWith("/") && !/^[A-Za-z]:[\\/]/.test(cwd)) return null;
  const name = cwd.split(/[\\/]/).filter(Boolean).at(-1);
  if (!name || /^[A-Za-z]:$/.test(name)) return null;
  return { name, cwd };
}

export function ceoRunners(overview: AgentOverview): CeoChoice[] {
  return overview.agents.filter((agent) => agent.state === "ready").map((agent) => ({ id: agent.id, name: agent.name, harness: agent.id }));
}

export function isCeoRunning(ceo: CeoBinding | null, chat: { id: string; turns: readonly ChatTurn[] } | undefined): boolean {
  return ceo !== null && chat?.id === ceo.chat_id && chat.turns.length > 0;
}
