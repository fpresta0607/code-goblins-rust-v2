import { DialogueFrame } from "../dialogue-frame";
import { Keycap } from "../keycap";
import { TextButton } from "../text-button";
import type { AgentStatus } from "../agent-status";
import { AgentRow } from "./agent-row";
import { CardFoot } from "./card-foot";
import { CardHeader } from "./card-header";

export type SetupAgent = { id: string; name: string; harness: string; status: AgentStatus };

type SetupAgentsCardProps = {
  agents: readonly SetupAgent[];
  onAct: (id: string) => void;
  onSkip: () => void;
  onContinue: () => void;
};

export function SetupAgentsCard({ agents, onAct, onSkip, onContinue }: SetupAgentsCardProps) {
  return (
    <DialogueFrame className="w-setup max-w-full">
      <CardHeader persona="ceo" title="First, your agents" meta="1 of 3" />
      <div className="grid">
        {agents.map((agent) => (
          <AgentRow key={agent.id} name={agent.name} harness={agent.harness} status={agent.status} onAct={() => onAct(agent.id)} />
        ))}
      </div>
      <CardFoot>
        <TextButton onClick={onSkip}>Skip</TextButton>
        <span className="flex-1" />
        <Keycap onClick={onContinue}>Continue</Keycap>
      </CardFoot>
    </DialogueFrame>
  );
}
