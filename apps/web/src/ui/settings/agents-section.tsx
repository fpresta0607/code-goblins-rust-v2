import type { ReactNode } from "react";
import type { Account, AgentDefaults, AgentModels, AgentOverview, PendingUpdate } from "../../settings-api";
import { agentList, type ListedAgent } from "../agent-list";
import { ListGroup } from "../list-group";
import { LoadLine } from "../load-line";
import type { Loadable } from "../loadable";
import { Loaded } from "../loaded";
import { StateLine } from "../state-line";
import { AccountRow } from "./account-row";
import { AgentLine } from "./agent-line";
import { AvailableLine } from "./available-line";
import { MoreAgents } from "./more-agents";

type AgentsSectionProps = {
  agents: Loadable<AgentOverview>;
  accounts: Loadable<readonly Account[]>;
  models: Loadable<AgentModels>;
  /** Pending updates, to offer an agent its own. */
  updates: readonly PendingUpdate[];
  openAccountId: string | null;
  isMoreAgentsOpen: boolean;
  steps?: Readonly<Record<string, ReactNode>>;
  failure?: string;
  isBusy?: boolean;
  now: number;
  onOpenAccount: (accountId: string | null) => void;
  onSignIn: (agentId: string) => void;
  onSetDefaults?: (agentId: string, defaults: AgentDefaults) => void;
  onRefreshPrices?: () => void;
  onApplyUpdate: (update: PendingUpdate) => void;
  onInstall: (agentId: string) => void;
  onToggleMoreAgents: () => void;
  onRetry: () => void;
  onRetryAccounts: () => void;
  onRetryModels: () => void;
};

export function AgentsSection({ agents, accounts, models, updates, openAccountId, isMoreAgentsOpen, steps = {}, failure, isBusy = false, now, ...actions }: AgentsSectionProps) {
  const known = accounts.status === "ready" ? accounts.data : [];
  const accountRow = (account: Account) => (
    <AccountRow
      key={account.id}
      account={account}
      models={models}
      isOpen={account.id === openAccountId}
      now={now}
      onToggle={() => actions.onOpenAccount(account.id === openAccountId ? null : account.id)}
      isBusy={isBusy}
      onSignIn={() => actions.onSignIn(account.agent_id)}
      onSetDefaults={actions.onSetDefaults ? (defaults) => actions.onSetDefaults?.(account.agent_id, defaults) : undefined}
      onRefreshPrices={actions.onRefreshPrices}
      onRetryModels={actions.onRetryModels}
    />
  );
  const agentRow = (agent: ListedAgent) => {
    if (agent.available) return <AvailableLine agent={agent.available} isBusy={isBusy} onInstall={() => actions.onInstall(agent.id)} />;
    const update = updates.find((candidate) => candidate.kind === "agent" && candidate.id === agent.id && candidate.state === "ready");
    const isSignInOnAccount = agent.accounts.some((account) => account.state === "signed_out");
    return (
      <AgentLine
        agent={agent.installed}
        isBusy={isBusy}
        onSignIn={steps[agent.id] || isSignInOnAccount ? undefined : () => actions.onSignIn(agent.id)}
        onUpdate={update ? () => actions.onApplyUpdate(update) : undefined}
      />
    );
  };
  return (
    <>
      <Loaded state={agents} unavailable="Agents are not reported yet" onRetry={actions.onRetry}>
        {(overview) => {
          const list = agentList(overview, known);
          return (
            <>
              {list.agents.map((agent) => (
                <div key={agent.id} role="group" aria-label={agent.name} data-setting={`agent:${agent.id}`} className="grid gap-1">
                  {agentRow(agent)}
                  {steps[agent.id]}
                  {agent.accounts.length > 0 && <div className="grid gap-1 pl-8">{agent.accounts.map(accountRow)}</div>}
                </div>
              ))}
              {list.otherAccounts.length > 0 && <ListGroup label="Other accounts">{list.otherAccounts.map(accountRow)}</ListGroup>}
              <MoreAgents agents={list.more} isOpen={isMoreAgentsOpen} isBusy={isBusy} onToggle={actions.onToggleMoreAgents} onInstall={actions.onInstall} />
            </>
          );
        }}
      </Loaded>
      {accounts.status !== "ready" && !(accounts.status === "loading" && agents.status === "loading") && <LoadLine state={accounts} unavailable="Accounts are not reported yet" onRetry={actions.onRetryAccounts} />}
      {failure && <StateLine kind="error" text={failure} />}
    </>
  );
}
