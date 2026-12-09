import type { Decision } from "../decision-queue";
import { RunCard } from "../ui/cards/run-card";
import { providerName } from "../ui/provider-name";
import { summarizeDecision } from "./decision-copy";
import type { DecisionPager } from "./decision-pager";
import { useShell } from "./shell-context";

type ApprovalDecisionCardProps = {
  decision: Extract<Decision, { kind: "approval" }>;
  pager: DecisionPager;
};

/** A connector tool call waiting for approval. Run approves this exact call and Skip denies it. */
export function ApprovalDecisionCard({ decision, pager }: ApprovalDecisionCardProps) {
  const { decisions, crewSources } = useShell();
  const { approval } = decision;
  const hasArguments = Object.keys(approval.arguments).length > 0;
  const command = hasArguments ? `${approval.tool} ${JSON.stringify(approval.arguments)}` : approval.tool;
  const summary = summarizeDecision(decision, crewSources);
  return (
    <RunCard
      data-feature="approval-card"
      persona={summary.persona}
      asker={summary.title}
      command={command}
      facts={[{ icon: "plug", text: providerName(approval.server_id) }]}
      pager={pager.total > 1 ? pager : undefined}
      isBusy={decisions.busyId !== null}
      onCopy={() => void navigator.clipboard.writeText(command)}
      onSkip={() => void decisions.decideApproval(decision.id, approval, false)}
      onRun={() => void decisions.decideApproval(decision.id, approval, true)}
    />
  );
}
