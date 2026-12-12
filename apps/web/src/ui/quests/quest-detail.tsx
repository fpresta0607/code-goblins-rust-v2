import { useState } from "react";
import type { Loadable } from "../loadable";
import type { QuestRouteView } from "../quest-route-rules";
import { ListGroup } from "../list-group";
import { StageMap } from "../stage-map";
import { StateLine } from "../state-line";
import { AssignmentLines } from "./assignment-lines";
import { CheckTimeline } from "./check-timeline";
import type { QuestWorkView } from "./edit-types";
import { QuestEdits } from "./quest-edits";
import { QuestRoute } from "./quest-route";
import type { QuestDetailView } from "./quest-types";

type QuestDetailProps = {
  quest: QuestDetailView;
  work: QuestWorkView | null;
  route: Loadable<QuestRouteView> | null;
  initialCheckId?: string;
  onRetryChecks: () => void;
  onOpenQuest: (taskId: string) => void;
  onDecideOverlap: (overlapId: string, continues: string, reason: string) => void;
  onRetryEdits: () => void;
  onRetryRoute: () => void;
};

export function QuestDetail({ quest, work, route, initialCheckId, onRetryChecks, onOpenQuest, onDecideOverlap, onRetryEdits, onRetryRoute }: QuestDetailProps) {
  const [chosenStageId, setChosenStageId] = useState<string | null>(null);
  const [openCheckId, setOpenCheckId] = useState<string | null>(initialCheckId ?? null);
  const stages = quest.rows.flat();
  const stage = stages.find((candidate) => candidate.id === chosenStageId) ?? stages.filter((candidate) => candidate.isReached).at(-1) ?? stages[0];
  return (
    <div data-feature="quest-stage-map" className="grid gap-3 py-2">
      {quest.spendApprovals}
      {quest.tier && <p className="text-xs text-muted">{quest.tier}</p>}
      {work && <AssignmentLines assignment={work.assignment} waitsFor={work.waitsFor} onOpenQuest={onOpenQuest} />}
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
      {!!quest.acceptanceChecks?.length && (
        <ListGroup label="Acceptance checks">
          <ol className="grid list-decimal gap-1 pl-6 text-sm wrap-anywhere">
            {quest.acceptanceChecks.map((check, index) => (
              <li key={index}><bdi>{check}</bdi></li>
            ))}
          </ol>
        </ListGroup>
      )}
      {route && <QuestRoute route={route} onRetry={onRetryRoute} />}
      {work?.edits && <QuestEdits edits={work.edits} decision={work.decision} onDecide={onDecideOverlap} onOpenQuest={onOpenQuest} onRetry={onRetryEdits} />}
    </div>
  );
}
