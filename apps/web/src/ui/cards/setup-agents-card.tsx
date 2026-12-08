import { DialogueFrame } from "../dialogue-frame";
import { Keycap } from "../keycap";
import type { AgentStatus } from "../agent-status";
import type { Loadable } from "../loadable";
import { Loaded } from "../loaded";
import { StateLine } from "../state-line";
import { AgentRow } from "./agent-row";
import { CardFoot } from "./card-foot";
import { CardHeader } from "./card-header";

/** One agent on the first run's card. A reason is the engine's own words for a failure or an agent it cannot install. */
export type SetupAgent = { id: string; name: string; harness: string; status: AgentStatus; reason?: string };

type SetupAgentsCardProps = {
  agents: Loadable<readonly SetupAgent[]>;
  /** While a press is with the engine, no other press is offered. */
  isBusy?: boolean;
  failure?: string;
  onAct: (id: string) => void;
  onRetry?: () => void;
  onContinue: () => void;
};

export function SetupAgentsCard({ agents, isBusy = false, failure, onAct, onRetry, onContinue }: SetupAgentsCardProps) {
  return (
    <DialogueFrame className="w-setup max-w-full">
      <CardHeader persona="ceo" title="First, your agents" meta="1 of 3" />
      <div className="grid">
        <Loaded state={agents} unavailable="Agents are not reported yet" onRetry={onRetry}>
          {(rows) =>
            rows.length === 0 ? (
              <StateLine kind="note" text="No agents found" />
            ) : (
              rows.map((agent) => (
                <AgentRow key={agent.id} name={agent.name} harness={agent.harness} status={agent.status} reason={agent.reason} isBusy={isBusy} onAct={() => onAct(agent.id)} />
              ))
            )
          }
        </Loaded>
        {failure && <StateLine kind="error" text={failure} />}
      </div>
      <CardFoot>
        <Keycap onClick={onContinue}>Continue</Keycap>
      </CardFoot>
    </DialogueFrame>
  );
}
