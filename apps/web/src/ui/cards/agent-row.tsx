import { Icon } from "../../Icon";
import { agentActionLabel, agentStatusText, type AgentStatus } from "../agent-status";
import { TextButton } from "../text-button";
import { AccountLine } from "./account-line";

type AgentRowProps = {
  name: string;
  harness: string;
  status: AgentStatus;
  /** The engine's own words, after the status. */
  reason?: string;
  isBusy?: boolean;
  onAct: () => void;
};

/** One agent with at most one press, or the mark of a state the engine reported. A state with neither shows its words alone. */
export function AgentRow({ name, harness, status, reason, isBusy = false, onAct }: AgentRowProps) {
  const actionLabel = agentActionLabel(status);
  const text = agentStatusText(status);
  return (
    <AccountLine harness={harness} name={name} detail={reason ? `${text}, ${reason}` : text}>
      {actionLabel ? (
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
