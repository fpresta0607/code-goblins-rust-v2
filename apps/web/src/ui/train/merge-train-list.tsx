import { useId } from "react";
import { ListGroup } from "../list-group";
import { StateLine } from "../state-line";
import { TrainControl } from "./train-control";
import { TrainHold } from "./train-hold";
import { TrainRow } from "./train-row";
import type { HoldControl, RemovalState, TrainGroupView, TrainRowView } from "./train-types";

type MergeTrainListProps = {
  groups: readonly TrainGroupView[];
  removal: RemovalState;
  holdControl?: HoldControl;
  onOpenQuest: (taskId: string) => void;
  onRemove: (entryId: string) => void;
  onRetry: () => void;
  hasHeading?: boolean;
};

export function MergeTrainList({ groups, removal, holdControl, onOpenQuest, onRemove, onRetry, hasHeading = true }: MergeTrainListProps) {
  const headingId = useId();
  const trainRow = (row: TrainRowView) => (
    <TrainRow
      key={row.id}
      row={row}
      isRemoving={removal.busyEntryId === row.id}
      failure={removal.failure?.entryId === row.id ? removal.failure.message : null}
      onOpenQuest={onOpenQuest}
      onRemove={() => onRemove(row.id)}
    />
  );
  return (
    <section aria-labelledby={hasHeading ? headingId : undefined} aria-label={hasHeading ? undefined : "Merge train"} data-feature="merge-train" className="grid gap-3">
      {hasHeading && (
        <h3 id={headingId} className="font-semibold">
          Merge train
        </h3>
      )}
      {groups.map((group) => (
        <ListGroup key={group.projectId} label={group.name}>
          {group.content.kind === "error" ? (
            <StateLine kind="error" text={group.content.message} onRetry={onRetry} />
          ) : (
            <>
              {group.content.hold && <TrainHold hold={group.content.hold} />}
              {group.content.outOfDate && <StateLine kind="error" text={group.content.outOfDate} onRetry={onRetry} />}
              {holdControl && !group.content.outOfDate && (
                <TrainControl
                  key={group.content.hold ? JSON.stringify(group.content.hold) : "running"}
                  projectId={group.projectId}
                  isHeld={group.content.hold !== null}
                  control={holdControl}
                />
              )}
              {group.content.open.map(trainRow)}
              {group.content.moreOpen > 0 && <StateLine kind="note" text={`${group.content.moreOpen} more on the train`} />}
              {group.content.ended.map(trainRow)}
            </>
          )}
        </ListGroup>
      ))}
    </section>
  );
}
