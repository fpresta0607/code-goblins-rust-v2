import { ListGroup } from "../list-group";
import type { Loadable } from "../loadable";
import { StateLine } from "../state-line";
import { ChangedFiles } from "./changed-files";
import type { DecisionState, EditsView } from "./edit-types";
import { OverlapRow } from "./overlap-row";
import { ReportedEdits } from "./reported-edits";

type QuestEditsProps = {
  edits: Loadable<EditsView>;
  decision: DecisionState;
  onDecide: (overlapId: string, continues: string, reason: string) => void;
  onOpenQuest: (taskId: string) => void;
  onRetry: () => void;
};

export function QuestEdits({ edits, decision, onDecide, onOpenQuest, onRetry }: QuestEditsProps) {
  if (edits.status === "error") return <StateLine kind="error" text={edits.message} onRetry={onRetry} />;
  if (edits.status !== "ready") return null;
  const { overlaps, moreOverlaps, reported, moreReported } = edits.data;
  return (
    <>
      {overlaps.length > 0 && (
        <ListGroup label="Overlaps" data-feature="quest-overlaps">
          <div className="grid">
            {overlaps.map((overlap) => (
              <OverlapRow
                key={overlap.id}
                overlap={overlap}
                isBusy={decision.busyOverlapId !== null}
                failure={decision.failure?.overlapId === overlap.id ? decision.failure.message : null}
                onDecide={(continues, reason) => onDecide(overlap.id, continues, reason)}
                onOpenQuest={onOpenQuest}
              />
            ))}
          </div>
          {moreOverlaps > 0 && <StateLine kind="note" text={`${moreOverlaps} more`} />}
        </ListGroup>
      )}
      <ChangedFiles {...edits.data} />
      {reported.length > 0 && <ReportedEdits reported={reported} moreReported={moreReported} />}
    </>
  );
}
