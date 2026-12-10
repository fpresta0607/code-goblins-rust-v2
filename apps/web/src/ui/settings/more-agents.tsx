import { useState } from "react";
import { Icon } from "../../Icon";
import type { AvailableAgent } from "../../settings-api";
import { AccountLine } from "../cards/account-line";
import { StateLine } from "../state-line";
import { TextField } from "../text-field";
import { AvailableLine } from "./available-line";

type MoreAgentsProps = {
  agents: readonly AvailableAgent[];
  isOpen: boolean;
  isBusy?: boolean;
  onToggle: () => void;
  onInstall: (agentId: string) => void;
};

/** The registry's other agents behind one row, with a search of their own. */
export function MoreAgents({ agents, isOpen, isBusy = false, onToggle, onInstall }: MoreAgentsProps) {
  const [query, setQuery] = useState("");
  const search = query.trim().toLowerCase();
  const shown = agents.filter((agent) => agent.name.toLowerCase().includes(search));
  return (
    <div data-setting="more-agents" className="grid gap-1">
      <AccountLine lead={<Icon name="plus" className="mx-1 size-icon-lg text-muted" />} name="More agents" onSelect={onToggle} isOpen={isOpen} />
      {isOpen &&
        (agents.length === 0 ? (
          <StateLine kind="note" text="All installed" />
        ) : (
          <>
            <TextField icon="search" label="Search agents" value={query} onChange={setQuery} />
            {shown.length === 0 && <StateLine kind="note" text="Nothing matches" />}
            {shown.map((agent) => (
              <div key={agent.id} data-setting={`agent:${agent.id}`}>
                <AvailableLine agent={agent} isBusy={isBusy} onInstall={() => onInstall(agent.id)} />
              </div>
            ))}
          </>
        ))}
    </div>
  );
}
