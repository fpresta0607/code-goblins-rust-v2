import { useEffect } from "react";
import { Icon } from "../Icon";
import { CommandCenterPanel } from "../ui/cards/command-center-panel";
import { emptyPanel } from "../ui/empty-panels";
import { EmptyState } from "../ui/empty-state";
import { ApprovalDecisionCard } from "./approval-decision-card";
import { BudgetDecisionCard } from "./budget-decision-card";
import { CommandCenterTrain } from "./command-center-train";
import type { DecisionPager } from "./decision-pager";
import { trainGroups } from "./merge-train-model";
import { ModelDecisionCard } from "./model-decision-card";
import { LandingDecisionCard } from "./landing-decision-card";
import { PermissionDecisionCard } from "./permission-decision-card";
import { PlanDecisionCard } from "./plan-decision-card";
import { QuestionDecisionCard } from "./question-decision-card";
import { ElicitationDecisionCard } from "./elicitation-decision-card";
import { UnreadableDecisionCard } from "./unreadable-decision-card";
import { KeyDecisionCard } from "./key-decision-card";
import { SignInDecisionCard } from "./sign-in-decision-card";
import { useShell } from "./shell-context";
import { StatusLine } from "./status-line";
import { TileFrame } from "./tile-frame";

/** Everything waiting on the owner, one card at a time. The card on screen stays put while others arrive or resolve. */
export function CommandCenterTile({ tileId }: { tileId: string }) {
  const { decisions, mergeTrains, crewSources, tiles } = useShell();
  const { queue, cards, current, pinCard } = decisions;
  const currentId = current?.id ?? null;
  useEffect(() => {
    if (currentId) pinCard(currentId);
  }, [currentId, pinCard]);
  useEffect(() => () => pinCard(null), [pinCard]);
  const pager: DecisionPager = { position: decisions.position, total: cards.length, onPositionChange: decisions.showCard };
  const failure = current && decisions.failure?.id === current.id ? decisions.failure.message : "";
  const leftFailure = decisions.failure && !cards.some((card) => card.id === decisions.failure?.id) ? decisions.failure.message : "";
  const isEmpty =
    !current &&
    !decisions.isLoading &&
    !decisions.error &&
    !leftFailure &&
    !decisions.modelError &&
    !decisions.cardsError &&
    trainGroups(mergeTrains.trains, crewSources.tasks, String, Date.now()).length === 0;

  return (
    <TileFrame tileId={tileId} data-feature="command-center" lead={<Icon name="inbox" />} name="Command Center">
      {isEmpty ? (
        <EmptyState {...emptyPanel("command-center")} onBack={tiles.backFrom(tileId)} />
      ) : current?.kind === "plan" ? (
        <PlanDecisionCard key={current.id} decision={current} pager={pager} failure={failure} />
      ) : (
        <CommandCenterPanel isWaiting={queue.length > 0}>
          {current?.kind === "question" && <QuestionDecisionCard key={current.id} decision={current} pager={pager} />}
          {current?.kind === "permission" && <PermissionDecisionCard key={current.id} decision={current} pager={pager} />}
          {current?.kind === "approval" && <ApprovalDecisionCard key={current.id} decision={current} pager={pager} />}
          {current?.kind === "decision-model" && <ModelDecisionCard key={current.id} decision={current} pager={pager} />}
          {current?.kind === "landing" && <LandingDecisionCard key={current.id} decision={current} pager={pager} tileId={tileId} />}
          {current?.kind === "sign-in" && <SignInDecisionCard key={current.id} decision={current} pager={pager} />}
          {current?.kind === "key" && <KeyDecisionCard key={current.id} decision={current} pager={pager} />}
          {current?.kind === "elicitation" && <ElicitationDecisionCard key={current.id} decision={current} pager={pager} />}
          {current?.kind === "budget" && <BudgetDecisionCard key={current.id} decision={current} pager={pager} tileId={tileId} />}
          {current?.kind === "unreadable" && <UnreadableDecisionCard key={current.id} decision={current} pager={pager} />}
          {(failure || leftFailure) && <StatusLine tone="danger" text={failure || leftFailure} />}
          {decisions.modelError && !decisions.error && <StatusLine tone="danger" text={decisions.modelError} />}
          {decisions.cardsError && !decisions.error && <StatusLine tone="danger" text={decisions.cardsError} />}
          {!current && <StatusLine text={decisions.isLoading ? "Checking for cards" : decisions.error || "Nothing needs you"} tone={decisions.error ? "danger" : "muted"} />}
          <CommandCenterTrain tileId={tileId} />
        </CommandCenterPanel>
      )}
    </TileFrame>
  );
}
