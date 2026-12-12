import type { Decision } from "../decision-queue";
import { CardFoot } from "../ui/cards/card-foot";
import { CardHeader } from "../ui/cards/card-header";
import { CardPager } from "../ui/cards/card-pager";
import { ReviewCard } from "../ui/cards/review-card";
import { DialogueFrame } from "../ui/dialogue-frame";
import { Keycap } from "../ui/keycap";
import { TextButton } from "../ui/text-button";
import { summarizeDecision } from "./decision-copy";
import type { DecisionPager } from "./decision-pager";
import { useShell } from "./shell-context";
import { StatusLine } from "./status-line";

type EventDecisionProps = {
  decision: Extract<Decision, { kind: "event" }>;
  pager: DecisionPager;
  tileId: string;
};

export function EventDecisionCard({ decision, pager, tileId }: EventDecisionProps) {
  const { crewSources, decisions, mergeTrains, tiles, openSettings, newQuest, isPhone } = useShell();
  const { card } = decision;
  const summary = summarizeDecision(decision, crewSources);
  const isBusy = decisions.busyId !== null;
  if (card.kind === "review") {
    const { removal } = mergeTrains;
    return (
      <>
        <ReviewCard
          persona={summary.persona}
          asker={card.title}
          pager={pager.total > 1 ? pager : undefined}
          facts={[
            { icon: "check", text: <span className="wrap-anywhere">Verified by {card.gate_id}</span> },
            { icon: "merge", text: <code className="min-w-0 text-xs wrap-anywhere">{card.head}</code> },
          ]}
          isBusy={isBusy || removal.busyEntryId === card.entry_id}
          onOpenChanges={() => tiles.open({ kind: "quests", questId: card.task_id }, tileId)}
          onMerge={() => void decisions.approveMerge(decision.id, card)}
          onSendBack={() => mergeTrains.remove(card.entry_id)}
        />
        {removal.failure?.entryId === card.entry_id && <StatusLine tone="danger" text={removal.failure.message} />}
      </>
    );
  }
  const isUpdate = card.kind === "update_ready";
  const isStopped = card.kind === "ceo_stopped";
  const detail = isUpdate ? `Version ${card.version}` : isStopped ? `Turn ${card.state}` : card.title;
  const open = () => {
    if (isUpdate) openSettings("about");
    else if (isStopped) newQuest();
    else tiles.open({ kind: "quests", questId: card.task_id }, tileId);
  };
  return (
    <DialogueFrame data-feature={`notice-${isUpdate ? "update" : isStopped ? "stopped" : "shipped"}`}>
      <CardHeader persona={summary.persona} title={summary.detail} state={isStopped ? "failed" : isUpdate ? "idle" : "done"} />
      <p className="wrap-anywhere">{isUpdate && `${card.name} `}{detail}</p>
      <CardFoot>
        {pager.total > 1 && <CardPager index={pager.position} total={pager.total} onChange={pager.onPositionChange} />}
        {!isPhone && <TextButton disabled={isBusy} onClick={() => void decisions.acknowledge(decision.id, card)}>Dismiss</TextButton>}
        <span className="flex-1" />
        <Keycap onClick={open}>{isUpdate ? "About" : isStopped ? "Open CEO" : "Open quest"}</Keycap>
      </CardFoot>
    </DialogueFrame>
  );
}
