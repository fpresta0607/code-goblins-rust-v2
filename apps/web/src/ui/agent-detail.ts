import type { InstalledAgent } from "../settings-api";

export type AgentAction = "sign-in" | "update";

const STATE_WORDS: Readonly<Record<InstalledAgent["state"], string>> = {
  ready: "ready",
  needs_sign_in: "waiting",
  installed: "installed",
  failed: "failed",
};

const BILLING_WORDS = { plan: "plan", per_use: "per use" } as const;

export const AGENT_ACTION_LABELS: Readonly<Record<AgentAction, string>> = { "sign-in": "Sign in", update: "Update" };

export function agentStateWord(state: InstalledAgent["state"]): string {
  return STATE_WORDS[state];
}

/** The one action an installed agent offers. Sign-in comes first: without it the agent takes no work. */
export function agentAction(agent: InstalledAgent, hasUpdate: boolean): AgentAction | null {
  if (agent.sign_in) return null;
  if (agent.state === "needs_sign_in") return "sign-in";
  if (agent.state === "installed") return null;
  return hasUpdate ? "update" : null;
}

/** Version, how its work is charged, its state in one word, and why when it failed. */
export function agentDetail(agent: InstalledAgent): string {
  const parts = [agent.version];
  if (agent.billing) parts.push(BILLING_WORDS[agent.billing]);
  parts.push(agent.sign_in ? "signing in" : agentStateWord(agent.state));
  const reason = agent.reason?.message.trim();
  if (agent.state === "failed" && reason) parts.push(reason);
  return parts.join(", ");
}

/** Registry agents that are not installed yet, by name. */
export function availableAgents<Listing extends { id: string; name: string }>(registry: readonly Listing[], installed: readonly { id: string }[]): Listing[] {
  const installedIds = new Set(installed.map((agent) => agent.id));
  return registry.filter((listing) => !installedIds.has(listing.id)).sort((left, right) => left.name.localeCompare(right.name));
}
