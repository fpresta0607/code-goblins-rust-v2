import { useEffect, useRef, useState } from "react";
import { cardPosition } from "../decision-queue";
import { Icon } from "../Icon";
import { CommandCenterPanel } from "../ui/cards/command-center-panel";
import { ApprovalDecisionCard } from "./approval-decision-card";
import type { DecisionPager } from "./decision-pager";
import { PermissionDecisionCard } from "./permission-decision-card";
import { PlanDecisionCard } from "./plan-decision-card";
import { QuestionDecisionCard } from "./question-decision-card";
import { useShell } from "./shell-context";
import { StatusLine } from "./status-line";
import { TileFrame } from "./tile-frame";

/** Everything waiting on the owner, one card at a time. The card under the owner never changes on its own. */
export function CommandCenterTile({ tileId }: { tileId: string }) {
  const { decisions } = useShell();
  const { queue } = decisions;
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const lastPosition = useRef(0);
  const position = cardPosition(queue, selectedId, lastPosition.current);
  const decision = queue.at(position);
  useEffect(() => {
    lastPosition.current = position;
    if (decision && decision.id !== selectedId) setSelectedId(decision.id);
  }, [decision, position, selectedId]);

  const pager: DecisionPager = { position, total: queue.length, onPositionChange: (next) => setSelectedId(queue.at(next)?.id ?? null) };
  const failure = decision && decisions.failure?.id === decision.id ? decisions.failure.message : "";

  return (
    <TileFrame tileId={tileId} lead={<Icon name="inbox" />} name="Command Center">
      {decision?.kind === "plan" ? (
        <>
          <PlanDecisionCard key={decision.id} decision={decision} pager={pager} />
          {failure && <StatusLine tone="danger" text={failure} className="px-6 pb-4" />}
        </>
      ) : (
        <CommandCenterPanel isWaiting={queue.length > 0}>
          {decision?.kind === "question" && <QuestionDecisionCard key={decision.id} decision={decision} pager={pager} />}
          {decision?.kind === "permission" && <PermissionDecisionCard key={decision.id} decision={decision} pager={pager} />}
          {decision?.kind === "approval" && <ApprovalDecisionCard key={decision.id} decision={decision} pager={pager} />}
          {failure && <StatusLine tone="danger" text={failure} />}
          {!decision && <StatusLine text={decisions.isLoading ? "Checking for cards" : decisions.error || "Nothing needs you"} tone={decisions.error ? "danger" : "muted"} />}
        </CommandCenterPanel>
      )}
    </TileFrame>
  );
}
