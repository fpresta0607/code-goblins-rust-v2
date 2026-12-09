import { useEffect } from "react";
import { Icon } from "../Icon";
import { CommandCenterPanel } from "../ui/cards/command-center-panel";
import { ApprovalDecisionCard } from "./approval-decision-card";
import { CommandCenterTrain } from "./command-center-train";
import type { DecisionPager } from "./decision-pager";
import { LandingDecisionCard } from "./landing-decision-card";
import { PermissionDecisionCard } from "./permission-decision-card";
import { PlanDecisionCard } from "./plan-decision-card";
import { QuestionDecisionCard } from "./question-decision-card";
import { useShell } from "./shell-context";
import { StatusLine } from "./status-line";
import { TileFrame } from "./tile-frame";

/** Everything waiting on the owner, one card at a time. The card on screen stays put while others arrive or resolve. */
export function CommandCenterTile({ tileId }: { tileId: string }) {
  const { decisions } = useShell();
  const { queue, cards, current, pinCard } = decisions;
  const currentId = current?.id ?? null;
  useEffect(() => {
    if (currentId) pinCard(currentId);
  }, [currentId, pinCard]);
  useEffect(() => () => pinCard(null), [pinCard]);
  const pager: DecisionPager = { position: decisions.position, total: cards.length, onPositionChange: decisions.showCard };
  const failure = current && decisions.failure?.id === current.id ? decisions.failure.message : "";

  return (
    <TileFrame tileId={tileId} data-feature="command-center" lead={<Icon name="inbox" />} name="Command Center">
      {current?.kind === "plan" ? (
        <PlanDecisionCard key={current.id} decision={current} pager={pager} failure={failure} />
      ) : (
        <CommandCenterPanel isWaiting={queue.length > 0}>
          {current?.kind === "question" && <QuestionDecisionCard key={current.id} decision={current} pager={pager} />}
          {current?.kind === "permission" && <PermissionDecisionCard key={current.id} decision={current} pager={pager} />}
          {current?.kind === "approval" && <ApprovalDecisionCard key={current.id} decision={current} pager={pager} />}
          {current?.kind === "landing" && <LandingDecisionCard key={current.id} decision={current} pager={pager} tileId={tileId} />}
          {failure && <StatusLine tone="danger" text={failure} />}
          {!current && <StatusLine text={decisions.isLoading ? "Checking for cards" : decisions.error || "Nothing needs you"} tone={decisions.error ? "danger" : "muted"} />}
          <CommandCenterTrain tileId={tileId} />
        </CommandCenterPanel>
      )}
    </TileFrame>
  );
}
