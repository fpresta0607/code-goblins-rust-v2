import type { AvailableAgent } from "../../settings-api";
import { AgentMark } from "../agent-mark";
import { AccountLine } from "../cards/account-line";
import { TextButton } from "../text-button";

type AvailableLineProps = {
  agent: AvailableAgent;
  isBusy?: boolean;
  onInstall: () => void;
};

/** An agent that can be installed here: its mark, version and one press. */
export function AvailableLine({ agent, isBusy = false, onInstall }: AvailableLineProps) {
  return (
    <AccountLine lead={<AgentMark id={agent.id} className="mx-1 size-icon-lg" />} name={agent.name} detail={agent.state === "failed" ? `${agent.version}, install failed` : agent.version}>
      <TextButton aria-label={`Install ${agent.name}`} disabled={isBusy} onClick={onInstall}>
        Install
      </TextButton>
    </AccountLine>
  );
}
