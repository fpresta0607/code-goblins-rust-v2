import { Fragment, type ReactNode } from "react";
import { Icon } from "../../Icon";
import type { InstalledAgent, PendingUpdate, RegistryAgent } from "../../settings-api";
import { availableAgents } from "../agent-detail";
import { AccountLine } from "../cards/account-line";
import { ListGroup } from "../list-group";
import type { Loadable } from "../loadable";
import { Loaded } from "../loaded";
import { StateLine } from "../state-line";
import { AgentLine } from "./agent-line";
import { RegistryList } from "./registry-list";

type AgentsSectionProps = {
  agents: Loadable<readonly InstalledAgent[]>;
  registry: Loadable<readonly RegistryAgent[]>;
  /** Pending updates, to offer an agent its own. */
  updates: readonly PendingUpdate[];
  isRegistryOpen: boolean;
  steps?: Readonly<Record<string, ReactNode>>;
  failure?: string;
  isBusy?: boolean;
  onSignIn: (agentId: string) => void;
  onApplyUpdate: (update: PendingUpdate) => void;
  onInstall: (agentId: string) => void;
  onToggleRegistry: () => void;
  onRetry: () => void;
  onRetryRegistry: () => void;
};

/** Installed agents, then the registry they are added from. */
export function AgentsSection({ agents, registry, updates, isRegistryOpen, steps = {}, failure, isBusy = false, onSignIn, onApplyUpdate, onInstall, onToggleRegistry, onRetry, onRetryRegistry }: AgentsSectionProps) {
  const installed = agents.status === "ready" ? agents.data : null;
  return (
    <ListGroup label="Agents">
      <Loaded state={agents} unavailable="Agents are not reported yet" onRetry={onRetry}>
        {(list) =>
          list.length === 0 ? (
            <StateLine kind="note" text="No agents installed" />
          ) : (
            list.map((agent) => {
              const update = updates.find((candidate) => candidate.kind === "agent" && candidate.id === agent.id && candidate.state === "ready");
              return (
                <Fragment key={agent.id}>
                  <AgentLine agent={agent} isBusy={isBusy} onSignIn={steps[agent.id] ? undefined : () => onSignIn(agent.id)} onUpdate={update ? () => onApplyUpdate(update) : undefined} />
                  {steps[agent.id]}
                </Fragment>
              );
            })
          )
        }
      </Loaded>
      <AccountLine
        lead={<Icon name="plus" className="mx-1 size-icon-lg text-muted" />}
        name="Add an agent"
        detail="from the agent registry"
        onSelect={onToggleRegistry}
        isOpen={isRegistryOpen}
      />
      {isRegistryOpen && (
        <Loaded state={registry} unavailable="The registry is not reported yet" onRetry={onRetryRegistry}>
          {(listings) => <RegistryList agents={availableAgents(listings, installed ?? [])} isBusy={isBusy} onInstall={installed ? onInstall : undefined} />}
        </Loaded>
      )}
      {failure && <StateLine kind="error" text={failure} />}
    </ListGroup>
  );
}
