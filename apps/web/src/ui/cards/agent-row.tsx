import { Icon } from "../../Icon";
import { agentActionLabel, agentStatusText, type AgentStatus } from "../agent-status";
import { TextButton } from "../text-button";
import { AccountLine } from "./account-line";

type AgentRowProps = {
  name: string;
  harness: string;
  status: AgentStatus;
  isBusy?: boolean;
  onAct?: () => void;
};

export function AgentRow({ name, harness, status, isBusy = false, onAct }: AgentRowProps) {
  const actionLabel = agentActionLabel(status);
  const detail = status === "missing" && window.goblinsDesktop === "windows" ? "Ubuntu setup" : agentStatusText(status);
  return (
    <AccountLine harness={harness} name={name} detail={detail}>
      {actionLabel && onAct ? (
        <TextButton aria-label={`${actionLabel} ${name}`} disabled={isBusy} onClick={onAct}>
          {actionLabel}
        </TextButton>
      ) : status === "signed-in" ? (
        <span role="img" aria-label="signed in" className="text-working">
          <Icon name="check" />
        </span>
      ) : (
        status === "failed" && (
          <span role="img" aria-label="failed" className="text-danger">
            <Icon name="warning" />
          </span>
        )
      )}
    </AccountLine>
  );
}
