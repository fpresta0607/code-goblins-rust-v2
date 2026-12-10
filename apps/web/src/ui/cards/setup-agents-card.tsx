import { Fragment, useRef, type HTMLAttributes, type ReactNode } from "react";
import { Icon } from "../../Icon";
import type { SetupAgents } from "../../shell/first-run-cards";
import type { AgentStatus } from "../agent-status";
import { DialogueFrame } from "../dialogue-frame";
import { IconButton } from "../icon-button";
import { Keycap } from "../keycap";
import type { Loadable } from "../loadable";
import { Loaded } from "../loaded";
import { StateLine } from "../state-line";
import { TextButton } from "../text-button";
import { TextField } from "../text-field";
import { AccountLine } from "./account-line";
import { AgentRow } from "./agent-row";
import { CardFoot } from "./card-foot";
import { CardHeader } from "./card-header";

export type SetupAgent = { id: string; name: string; harness: string; status: AgentStatus };

type SetupAgentsCardProps = Pick<HTMLAttributes<HTMLDivElement>, "data-feature"> & {
  agents: Loadable<SetupAgents>;
  steps?: Readonly<Record<string, ReactNode>>;
  isBusy?: boolean;
  failure?: string;
  isMoreOpen: boolean;
  query: string;
  onMoreChange: (isOpen: boolean) => void;
  onQueryChange: (query: string) => void;
  onAct: (id: string) => void;
  onRetry?: () => void;
  onContinue: () => void;
};

export function SetupAgentsCard({
  agents,
  steps = {},
  isBusy = false,
  failure,
  isMoreOpen,
  query,
  onMoreChange,
  onQueryChange,
  onAct,
  onRetry,
  onContinue,
  "data-feature": feature,
}: SetupAgentsCardProps) {
  const hasReturned = useRef(false);
  const isReady = agents.status === "ready" && agents.data.shown.some((agent) => agent.status === "signed-in");
  const close = () => {
    hasReturned.current = true;
    onMoreChange(false);
  };
  const row = (agent: SetupAgent) => (
    <Fragment key={agent.id}>
      <AgentRow name={agent.name} harness={agent.harness} status={agent.status} isBusy={isBusy} onAct={steps[agent.id] ? undefined : () => onAct(agent.id)} />
      {steps[agent.id]}
    </Fragment>
  );
  return (
    <DialogueFrame
      data-feature={feature}
      className="setup-card flex w-setup max-w-full flex-col"
      bodyClassName="flex min-h-0 flex-col gap-3 p-4"
      onKeyDown={(event) => {
        if (isMoreOpen && event.key === "Escape") close();
      }}
    >
      <CardHeader persona="ceo" title="First, your agents" meta="1 of 3" />
      {isMoreOpen && (
        <div className="flex items-center gap-2">
          <IconButton icon="back" label="Back" onClick={close} />
          <div className="min-w-0 flex-1">
            <TextField autoFocus icon="search" label="Search agents" value={query} onChange={onQueryChange} />
          </div>
        </div>
      )}
      <div data-feature={isMoreOpen ? "first-run-more" : undefined} className="-m-1 grid min-h-0 content-start overflow-y-auto p-1">
        <Loaded state={agents} unavailable="Agents are not reported yet" onRetry={onRetry}>
          {({ shown, more }) => {
            if (isMoreOpen) {
              const found = more.filter((agent) => agent.name.toLowerCase().includes(query.trim().toLowerCase()));
              return found.length === 0 ? <StateLine kind="note" text="No agents found" /> : found.map(row);
            }
            return (
              <>
                {shown.map(row)}
                {more.length > 0 && (
                  <AccountLine autoFocus={hasReturned.current} lead={<Icon name="plus" className="mx-1 size-icon-lg text-muted" />} name="More agents" onSelect={() => onMoreChange(true)}>
                    <span className="text-xs text-muted">{more.length}</span>
                  </AccountLine>
                )}
                {shown.length === 0 && more.length === 0 && <StateLine kind="note" text="No agents found" />}
              </>
            );
          }}
        </Loaded>
      </div>
      {failure && <StateLine kind="error" text={failure} />}
      <CardFoot>{isReady ? <Keycap onClick={onContinue}>Continue</Keycap> : <TextButton onClick={onContinue}>Continue</TextButton>}</CardFoot>
    </DialogueFrame>
  );
}
