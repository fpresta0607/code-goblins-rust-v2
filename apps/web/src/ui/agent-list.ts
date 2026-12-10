import { agentKey } from "../design-system/provider-identity.ts";
import type { Account, AgentOverview, AvailableAgent, InstalledAgent } from "../settings-api";

/** Claude Code, Codex and Pi, in that order. */
const MAIN_AGENT_KEYS: readonly string[] = ["claude-acp", "codex-acp", "pi-acp"];

export type ListedAgent = { id: string; name: string; accounts: Account[] } & ({ installed: InstalledAgent; available?: never } | { installed?: never; available: AvailableAgent });

export type AgentList = {
  /** The main agents, then the others on the computer. */
  agents: ListedAgent[];
  /** The agents behind More agents. One that cannot be installed here is not offered. */
  more: AvailableAgent[];
  /** Accounts of an agent that is not listed above. */
  otherAccounts: Account[];
};

const isMain = (id: string) => MAIN_AGENT_KEYS.includes(agentKey(id));

export function agentList(overview: AgentOverview, accounts: readonly Account[]): AgentList {
  const accountsOf = (agentId: string) => accounts.filter((account) => account.agent_id === agentId);
  const installed = (agent: InstalledAgent): ListedAgent => ({ id: agent.id, name: agent.name, installed: agent, accounts: accountsOf(agent.id) });
  const installable = overview.available.filter((agent) => agent.installable);
  const main = MAIN_AGENT_KEYS.flatMap((key): ListedAgent[] => {
    const onComputer = overview.agents.filter((agent) => agentKey(agent.id) === key);
    if (onComputer.length > 0) return onComputer.map(installed);
    return installable.filter((agent) => agentKey(agent.id) === key).map((agent) => ({ id: agent.id, name: agent.name, available: agent, accounts: accountsOf(agent.id) }));
  });
  const agents = [...main, ...overview.agents.filter((agent) => !isMain(agent.id)).map(installed)];
  const listed = new Set(agents.map((agent) => agent.id));
  return {
    agents,
    more: installable.filter((agent) => !isMain(agent.id)).sort((left, right) => left.name.localeCompare(right.name)),
    otherAccounts: accounts.filter((account) => !listed.has(account.agent_id)),
  };
}
