import { useState } from "react";
import { StageMap } from "../stage-map";
import { StateLine } from "../state-line";
import { CheckTimeline } from "./check-timeline";
import type { QuestDetailView } from "./quest-types";

type QuestDetailProps = {
  quest: QuestDetailView;
  initialCheckId?: string;
  onRetryChecks: () => void;
};

export function QuestDetail({ quest, initialCheckId, onRetryChecks }: QuestDetailProps) {
  const [chosenStageId, setChosenStageId] = useState<string | null>(null);
  const [openCheckId, setOpenCheckId] = useState<string | null>(initialCheckId ?? null);
  const stages = quest.rows.flat();
  const stage = stages.find((candidate) => candidate.id === chosenStageId) ?? stages.filter((candidate) => candidate.isReached).at(-1) ?? stages[0];
  return (
    <div data-feature="quest-stage-map" className="grid gap-3 py-2">
      {quest.tier && <p className="text-xs text-muted">{quest.tier}</p>}
      {stage ? (
        <>
          <StageMap
            label={`Stages of ${quest.title}`}
            rows={quest.rows}
            openStageId={stage.id}
            onSelectStage={(id) => {
              setChosenStageId(id);
              setOpenCheckId(null);
            }}
          />
          <CheckTimeline
            stage={stage}
            openCheckId={openCheckId}
            onToggleCheck={(id) => setOpenCheckId(id === openCheckId ? null : id)}
            onRetry={onRetryChecks}
          />
        </>
      ) : (
        <StateLine kind="note" text="No stages yet" />
      )}
    </div>
  );
}
