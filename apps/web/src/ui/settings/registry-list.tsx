import type { RegistryAgent } from "../../settings-api";
import { AgentMark } from "../agent-mark";
import { AccountLine } from "../cards/account-line";
import { StateLine } from "../state-line";
import { TextButton } from "../text-button";

type RegistryListProps = {
  agents: readonly RegistryAgent[];
  isBusy?: boolean;
  /** Absent while the installed agents are unknown: installing is then not offered. */
  onInstall?: (agentId: string) => void;
};

/** Agents the registry offers that are not installed, each one press from installed. */
export function RegistryList({ agents, isBusy = false, onInstall }: RegistryListProps) {
  if (agents.length === 0) return <StateLine kind="note" text="Every registry agent is installed" />;
  return (
    <>
      {agents.map((agent) => (
        <AccountLine key={agent.id} lead={<AgentMark id={agent.id} iconUrl={agent.icon_url} className="mx-1 size-icon-lg" />} name={agent.name} detail={agent.version}>
          {onInstall && (
            <TextButton aria-label={`Install ${agent.name}`} disabled={isBusy} onClick={() => onInstall(agent.id)}>
              Install
            </TextButton>
          )}
        </AccountLine>
      ))}
    </>
  );
}
