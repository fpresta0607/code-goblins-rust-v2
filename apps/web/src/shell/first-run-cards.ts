import { agentKey } from "../design-system/provider-identity.ts";
import type { FolderEntry } from "../folders-api.ts";
import type { AgentOverview, AvailableAgent, InstalledAgent } from "../settings-api.ts";
import { INSTALL_STEP, PARTS_STEP, type SetupDependency, type SetupReport, type SetupStep } from "../setup-api.ts";
import type { AgentStatus } from "../ui/agent-status.ts";
import { ready, type Loadable } from "../ui/loadable.ts";
import type { SetupAgent } from "../ui/cards/setup-agents-card";
import type { CeoChoice } from "../ui/cards/setup-ceo-card";
import type { CeoBinding, ChatTurn } from "../workspace-api";

export type FirstRunStep = "machine" | "agents" | "projects" | "ceo";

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

function isLegacyDuplicate(agent: { name: string }, listed: readonly { name: string }[]): boolean {
  return LEGACY_NAME.test(agent.name) && listed.some((other) => !LEGACY_NAME.test(other.name) && firstWord(other.name) === firstWord(agent.name));
}

const byName = (first: SetupAgent, second: SetupAgent) => first.name.localeCompare(second.name, "en", { sensitivity: "base" });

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

export type MachineState = "ready" | "missing" | "outdated" | "silent" | "optional";
export type MachineRow = { id: string; name: string; state: MachineState; version: string | null; detail: string | null };
export type MachineView = {
  rows: MachineRow[];
  lit: boolean[];
  readyCount: number;
  install: SetupStep | null;
  parts: SetupStep | null;
  byHand: SetupStep[];
  isWaiting: boolean;
};

const HERDR_CORE = "herdr_core";

function machineState(dependency: SetupDependency, prepared: ReadonlySet<string>): MachineState {
  if (!dependency.found) return prepared.has(dependency.id) ? "missing" : "optional";
  if (dependency.is_current === false) return "outdated";
  if (dependency.id === HERDR_CORE && dependency.version === null && dependency.is_current === null) return "silent";
  return "ready";
}

export function setupMachine(report: SetupReport): MachineView {
  const prepared = new Set(report.preparation.flatMap((step) => step.prepares));
  const all = report.dependencies.map((dependency) => {
    const state = machineState(dependency, prepared);
    const detail = state === "optional" || (dependency.id === "browser" && state !== "ready") ? dependency.detail : null;
    return { id: dependency.id, name: dependency.name, state, version: dependency.version, detail };
  });
  const counted = all.filter((row) => row.state !== "optional");
  const lit = counted.map((row) => row.state === "ready");
  return {
    rows: [...counted.filter((row) => row.state !== "ready" || row.id === "browser"), ...all.filter((row) => row.state === "optional")],
    lit,
    readyCount: lit.filter(Boolean).length,
    install: report.preparation.find((step) => step.id === INSTALL_STEP) ?? null,
    parts: report.preparation.find((step) => step.id === PARTS_STEP) ?? null,
    byHand: report.preparation.filter((step) => step.id !== INSTALL_STEP && step.id !== PARTS_STEP && step.by_hand !== null),
    isWaiting: report.preparation.length > 0,
  };
}

export function machineLoadable(state: Loadable<SetupReport | null>): Loadable<MachineView> {
  if (state.status !== "ready") return state;
  return state.data === null ? { status: "unavailable" } : ready(setupMachine(state.data));
}

export function partsPress(step: SetupStep): string {
  return step.title.startsWith("Update") ? "Update" : "Download";
}
