import { formatAge, type Decision } from "../decision-queue";
import { CardFoot } from "../ui/cards/card-foot";
import { CardHeader } from "../ui/cards/card-header";
import { CardPager } from "../ui/cards/card-pager";
import { DialogueFrame } from "../ui/dialogue-frame";
import { TextButton } from "../ui/text-button";
import { summarizeDecision } from "./decision-copy";
import type { DecisionPager } from "./decision-pager";
import { useShell } from "./shell-context";
import { StatusLine } from "./status-line";

type UnreadableDecisionCardProps = {
  decision: Extract<Decision, { kind: "unreadable" }>;
  pager: DecisionPager;
};

export function UnreadableDecisionCard({ decision, pager }: UnreadableDecisionCardProps) {
  const { decisions, crewSources } = useShell();
  const { card } = decision;
  const summary = summarizeDecision(decision, crewSources);
  return (
    <DialogueFrame data-feature="unreadable-card">
      <CardHeader persona={summary.persona} state="waiting" title={summary.title} meta={card.created_at_ms > 0 ? formatAge(decision.createdAtMs, Date.now()) : undefined} />
      <StatusLine tone="danger" text="This card cannot be shown" />
      <CardFoot>
        {pager.total > 1 && <CardPager index={pager.position} total={pager.total} onChange={pager.onPositionChange} />}
        <span className="flex-1" />
        {card.can_decline && (
          <TextButton disabled={decisions.busyId !== null} onClick={() => void decisions.dismissCard(decision.id, card)}>
            {card.is_over ? "Put away" : "Decline"}
          </TextButton>
        )}
      </CardFoot>
    </DialogueFrame>
  );
}
