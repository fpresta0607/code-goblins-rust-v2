import { useState } from "react";
import { decisionReason, MAX_REASON_BYTES } from "../../overlap-api";
import { StateLine } from "../state-line";
import { TextButton } from "../text-button";
import { TextField } from "../text-field";
import type { OverlapView, QuestLinkView } from "./edit-types";
import { QuestLink } from "./quest-link";

type OverlapRowProps = {
  overlap: OverlapView;
  isBusy: boolean;
  failure: string | null;
  onDecide: (continues: string, reason: string) => void;
  onOpenQuest: (taskId: string) => void;
};

const nameOf = (quest: QuestLinkView) => quest.title ?? quest.taskId;

export function OverlapRow({ overlap, isBusy, failure, onDecide, onOpenQuest }: OverlapRowProps) {
  const [draft, setDraft] = useState("");
  const reason = decisionReason(draft);
  const { decision } = overlap;
  const choices = overlap.quests.filter((quest) => quest.canContinue);
  const isOverrule = decision !== null;
  const decide = (taskId: string) => {
    if (reason !== null && !isBusy) onDecide(taskId, reason);
  };
  const [onlyChoice] = choices;
  const thisQuestId = overlap.quests.find((quest) => quest.isThisQuest)?.quest.taskId;
  const named = (quest: QuestLinkView) =>
    quest.taskId === thisQuestId ? <bdi className="font-semibold wrap-anywhere">{nameOf(quest)}</bdi> : <QuestLink quest={quest} onOpen={onOpenQuest} />;
  const decisionLines = decision && (
    <>
      <p className="flex flex-wrap items-baseline gap-x-1">
        {named(decision.continues)}
        <span>continues</span>
      </p>
      <p className="text-xs text-muted">{decision.by === "ceo" ? "Decided by the CEO" : "Decided by you"}</p>
      <p className="wrap-anywhere">
        <bdi>{decision.reason}</bdi>
      </p>
    </>
  );
  return (
    <div role="group" aria-label={`Overlap in ${overlap.path}`} className="grid gap-2 border-t border-divider px-2 py-3 first:border-t-0">
      <p className="flex flex-wrap items-baseline gap-x-3">
        <span className="min-w-0 flex-1 font-mono text-xs break-all">
          <bdi>{overlap.path}</bdi>
        </span>
        {overlap.marginLines > 0 && <span className="text-xs text-muted">Within {overlap.marginLines} lines</span>}
      </p>
      <ul className="grid gap-2">
        {overlap.quests.map(({ quest, lines, canContinue }) => (
          <li key={quest.taskId} className="flex flex-wrap items-center gap-x-3 gap-y-1">
            <span className="grid min-w-0 flex-1 justify-items-start">
              {named(quest)}
              <span className="text-xs text-muted">{lines}</span>
            </span>
            {canContinue && (
              <TextButton aria-label={`${nameOf(quest)} continues${isOverrule ? " instead" : ""}`} disabled={reason === null || isBusy} onClick={() => decide(quest.taskId)}>
                {isOverrule ? "Continues instead" : "Continues"}
              </TextButton>
            )}
          </li>
        ))}
      </ul>
      {decision?.by === "ceo" && <div className="grid gap-1">{decisionLines}</div>}
      {decision?.by === "owner" && (
        <div data-feature="quest-owner-decision" className="grid gap-1">
          {decisionLines}
        </div>
      )}
      {onlyChoice && (
        <TextField
          icon="edit"
          label={`Reason for ${overlap.path}`}
          placeholder="Reason"
          maxLength={MAX_REASON_BYTES}
          value={draft}
          onChange={setDraft}
          onEnter={choices.length === 1 ? () => decide(onlyChoice.quest.taskId) : undefined}
        />
      )}
      {failure && (
        <div data-feature="quest-overlap-refused">
          <StateLine kind="error" text={failure} />
        </div>
      )}
    </div>
  );
}
