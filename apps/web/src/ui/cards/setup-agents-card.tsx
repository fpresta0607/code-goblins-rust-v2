import { Fragment, type HTMLAttributes, type ReactNode } from "react";
import { DialogueFrame } from "../dialogue-frame";
import { Keycap } from "../keycap";
import type { AgentStatus } from "../agent-status";
import type { Loadable } from "../loadable";
import { Loaded } from "../loaded";
import { StateLine } from "../state-line";
import { AgentRow } from "./agent-row";
import { CardFoot } from "./card-foot";
import { CardHeader } from "./card-header";

export type SetupAgent = { id: string; name: string; harness: string; status: AgentStatus; reason?: string };

type SetupAgentsCardProps = Pick<HTMLAttributes<HTMLDivElement>, "data-feature"> & {
  agents: Loadable<readonly SetupAgent[]>;
  steps?: Readonly<Record<string, ReactNode>>;
  isBusy?: boolean;
  failure?: string;
  onAct: (id: string) => void;
  onRetry?: () => void;
  onContinue: () => void;
};

export function SetupAgentsCard({ agents, steps = {}, isBusy = false, failure, onAct, onRetry, onContinue, "data-feature": feature }: SetupAgentsCardProps) {
  return (
    <DialogueFrame data-feature={feature} className="w-setup max-w-full">
      <CardHeader persona="ceo" title="First, your agents" meta="1 of 3" />
      <div className="grid">
        <Loaded state={agents} unavailable="Agents are not reported yet" onRetry={onRetry}>
          {(rows) =>
            rows.length === 0 ? (
              <StateLine kind="note" text="No agents found" />
            ) : (
              rows.map((agent) => (
                <Fragment key={agent.id}>
                  <AgentRow
                    name={agent.name}
                    harness={agent.harness}
                    status={agent.status}
                    reason={agent.reason}
                    isBusy={isBusy}
                    onAct={steps[agent.id] ? undefined : () => onAct(agent.id)}
                  />
                  {steps[agent.id]}
                </Fragment>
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
