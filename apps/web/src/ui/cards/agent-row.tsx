import { Icon } from "../../Icon";
import { agentActionLabel, agentStatusText, type AgentStatus } from "../agent-status";
import { TextButton } from "../text-button";
import { AccountLine } from "./account-line";

type AgentRowProps = {
  name: string;
  harness: string;
  status: AgentStatus;
  onAct: () => void;
};

export function AgentRow({ name, harness, status, onAct }: AgentRowProps) {
  const actionLabel = agentActionLabel(status);
  return (
    <AccountLine harness={harness} name={name} detail={agentStatusText(status)}>
      {actionLabel ? (
        <TextButton onClick={onAct}>{actionLabel}</TextButton>
      ) : (
        <span role="img" aria-label="signed in" className="text-working">
          <Icon name="check" />
        </span>
      )}
    </AccountLine>
  );
}
