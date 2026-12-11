import { formatAge, type Decision } from "../decision-queue";
import { SpendCard } from "../ui/cards/spend-card";
import { summarizeDecision } from "./decision-copy";
import type { DecisionPager } from "./decision-pager";
import { useShell } from "./shell-context";

type SpendDecisionCardProps = {
  decision: Extract<Decision, { kind: "spend" }>;
  pager: DecisionPager;
};

export function SpendDecisionCard({ decision, pager }: SpendDecisionCardProps) {
  const { crewSources, decisions } = useShell();
  const summary = summarizeDecision(decision, crewSources);
  return (
    <SpendCard
      persona={summary.persona}
      title={summary.title}
      meta={formatAge(decision.createdAtMs, Date.now())}
      card={decision.card}
      pager={pager.total > 1 ? pager : undefined}
      isBusy={decisions.busyId !== null}
      onAllow={() => void decisions.allowSpend(decision.id, decision.card)}
      onDecline={() => void decisions.declineSpend(decision.id, decision.card)}
    />
  );
}
