import { formatAge, type Decision } from "../decision-queue";
import { ModelChangeCard } from "../ui/cards/model-change-card";
import { cardChanges } from "../ui/decision-model-rules";
import type { DecisionPager } from "./decision-pager";
import { useShell } from "./shell-context";

type ModelDecisionCardProps = {
  decision: Extract<Decision, { kind: "decision-model" }>;
  pager: DecisionPager;
};

export function ModelDecisionCard({ decision, pager }: ModelDecisionCardProps) {
  const { decisions } = useShell();
  const { card, model } = decision;
  return (
    <ModelChangeCard
      data-feature="decision-model-card"
      age={formatAge(decision.createdAtMs, Date.now())}
      text={card.text}
      changes={cardChanges(card, model)}
      pager={pager.total > 1 ? pager : undefined}
      isBusy={decisions.busyId !== null}
      onDecline={() => void decisions.settleModelCard(decision.id, card, false)}
      onApply={() => void decisions.settleModelCard(decision.id, card, true)}
    />
  );
}
