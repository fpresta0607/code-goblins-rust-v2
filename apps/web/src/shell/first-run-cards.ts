import type { AgentOverview, InstalledAgent } from "../settings-api.ts";
import type { AgentStatus } from "../ui/agent-status.ts";
import type { SetupAgent } from "../ui/cards/setup-agents-card";

/** The card the first run shows, and the agent chosen to run the CEO. */
export type FirstRunState = { step: "agents" | "projects" | "ceo"; profileId: string | null };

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

/** The agents card: every installed agent, then every agent on offer, as the engine reports them. */
export function setupAgents(overview: AgentOverview): SetupAgent[] {
  const installed = overview.agents.map((agent) =>
    withReason({ id: agent.id, name: agent.name, harness: agent.id, status: INSTALLED_STATUS[agent.state] }, agent.state === "failed" ? agent.reason?.message : null),
  );
  const available = overview.available.map((agent) => {
    const row = { id: agent.id, name: agent.name, harness: agent.id };
    if (!agent.installable) return withReason({ ...row, status: "unavailable" }, agent.unavailable_reason);
    if (agent.state === "failed") return withReason({ ...row, status: "install-failed" }, agent.reason?.message);
    return withReason({ ...row, status: "missing" }, null);
  });
  return [...installed, ...available];
}

/** A folder the owner typed, as the project it registers: named for its last part. Only a whole path names a folder. */
export function folderProject(path: string): { name: string; cwd: string } | null {
  const cwd = path.trim();
  if (!cwd.startsWith("/") && !/^[A-Za-z]:[\\/]/.test(cwd)) return null;
  const name = cwd.split(/[\\/]/).filter(Boolean).at(-1);
  if (!name || /^[A-Za-z]:$/.test(name)) return null;
  return { name, cwd };
}
