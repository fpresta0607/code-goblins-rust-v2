import { Icon } from "../../Icon";
import type { InstalledAgent } from "../../settings-api";
import { AGENT_ACTION_LABELS, agentAction, agentDetail, agentStateWord } from "../agent-detail";
import { AgentMark } from "../agent-mark";
import { AccountLine } from "../cards/account-line";
import { TextButton } from "../text-button";

type AgentLineProps = {
  agent: InstalledAgent;
  isBusy?: boolean;
  onSignIn?: () => void;
  /** Present when an update for this agent is ready. */
  onUpdate?: () => void;
};

/** One installed agent, drawn from what the registry and the agent report: its mark, version,
    how its work is charged, its state in one word, and at most one action. */
export function AgentLine({ agent, isBusy = false, onSignIn, onUpdate }: AgentLineProps) {
  const action = agentAction(agent, onUpdate !== undefined);
  const onAction = action === "sign-in" ? onSignIn : onUpdate;
  const stateWord = agentStateWord(agent.state);
  return (
    <AccountLine lead={<AgentMark id={agent.id} className="mx-1 size-icon-lg" />} name={agent.name} detail={agentDetail(agent)}>
      {action && onAction ? (
        <TextButton aria-label={`${AGENT_ACTION_LABELS[action]} ${agent.name}`} disabled={isBusy} onClick={onAction}>
          {AGENT_ACTION_LABELS[action]}
        </TextButton>
      ) : (
        (agent.state === "ready" || agent.state === "failed") && (
          <span role="img" aria-label={stateWord} className={agent.state === "failed" ? "text-danger" : "text-working"}>
            <Icon name={agent.state === "failed" ? "warning" : "check"} />
          </span>
        )
      )}
    </AccountLine>
  );
}
