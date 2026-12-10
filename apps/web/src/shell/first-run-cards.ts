import { agentKey } from "../design-system/provider-identity.ts";
import type { FolderEntry } from "../folders-api.ts";
import type { AgentOverview, AvailableAgent, InstalledAgent } from "../settings-api.ts";
import type { AgentStatus } from "../ui/agent-status.ts";
import type { SetupAgent } from "../ui/cards/setup-agents-card";
import type { CeoChoice } from "../ui/cards/setup-ceo-card";
import type { CeoBinding, ChatTurn } from "../workspace-api";

export type FirstRunStep = "agents" | "projects" | "ceo";

/** The agents the card always leads with, in this order. */
const MAIN_AGENTS: readonly string[] = ["claude-acp", "codex-acp", "pi-acp"];
const LEGACY_NAME = /\s*\(legacy[^)]*\)$/i;
const RECENT_MS = 30 * 24 * 60 * 60 * 1000;

const INSTALLED_STATUS: Readonly<Record<InstalledAgent["state"], AgentStatus>> = {
  ready: "signed-in",
  needs_sign_in: "found",
  installed: "installed",
  failed: "failed",
};

function installedRow(agent: InstalledAgent): SetupAgent {
  return { id: agent.id, name: agent.name, harness: agent.id, status: agent.sign_in ? "signing-in" : INSTALLED_STATUS[agent.state] };
}

function offeredRow(agent: AvailableAgent): SetupAgent {
  const status = !agent.installable ? "unavailable" : agent.state === "failed" ? "install-failed" : "missing";
  return { id: agent.id, name: agent.name, harness: agent.id, status };
}

const firstWord = (name: string) => name.split(" ")[0].toLowerCase();

/** An agent its publisher keeps only under an old name, while the new one is listed too. */
function isLegacyDuplicate(agent: { name: string }, listed: readonly { name: string }[]): boolean {
  return LEGACY_NAME.test(agent.name) && listed.some((other) => !LEGACY_NAME.test(other.name) && firstWord(other.name) === firstWord(agent.name));
}

const byName = (first: SetupAgent, second: SetupAgent) => first.name.localeCompare(second.name, "en", { sensitivity: "base" });

/** `shown` is the card itself; `more` is what waits behind More agents. */
export type SetupAgents = { shown: SetupAgent[]; more: SetupAgent[] };

export function setupAgents(overview: AgentOverview): SetupAgents {
  const installed = overview.agents.map(installedRow);
  const rows = [...installed, ...overview.available.map(offeredRow)];
  const main = MAIN_AGENTS.flatMap((key) => rows.find((row) => agentKey(row.id) === key) ?? []);
  const listed = [...overview.agents, ...overview.available];
  const more = overview.available
    .filter((agent) => agent.installable && !MAIN_AGENTS.includes(agentKey(agent.id)) && !isLegacyDuplicate(agent, listed))
    .map(offeredRow);
  return { shown: [...main, ...installed.filter((row) => !main.includes(row)).sort(byName)], more: more.sort(byName) };
}

export function repositories(folders: readonly FolderEntry[]): FolderEntry[] {
  return folders.filter((folder) => folder.changed_at_ms !== null).sort((first, second) => (second.changed_at_ms ?? 0) - (first.changed_at_ms ?? 0));
}

/** The repositories ticked to begin with: those changed in the last month, or the newest one. */
export function recentRepositories(listed: readonly FolderEntry[], now: number): string[] {
  const recent = listed.filter((folder) => now - (folder.changed_at_ms ?? 0) < RECENT_MS);
  return (recent.length > 0 ? recent : listed.slice(0, 1)).map((folder) => folder.path);
}

export function ceoRunners(overview: AgentOverview): CeoChoice[] {
  return overview.agents.filter((agent) => agent.state === "ready").map((agent) => ({ id: agent.id, name: agent.name, harness: agent.id }));
}

export function isCeoRunning(ceo: CeoBinding | null, chat: { id: string; turns: readonly ChatTurn[] } | undefined): boolean {
  return ceo !== null && chat?.id === ceo.chat_id && chat.turns.length > 0;
}
