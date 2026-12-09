import { ListGroup } from "../list-group";
import type { AssignmentView, QuestLinkView } from "./edit-types";
import { QuestLink } from "./quest-link";

const CHOICE_WORDS: Readonly<Record<AssignmentView["choice"], string>> = {
  join: "Added to the session of",
  queue: "Queued behind",
  new: "Started as a new session",
};

type AssignmentLinesProps = { assignment: AssignmentView | null; waitsFor: QuestLinkView | null; onOpenQuest: (taskId: string) => void };

export function AssignmentLines({ assignment, waitsFor, onOpenQuest }: AssignmentLinesProps) {
  return (
    <>
      {assignment && (
        <ListGroup label="CEO's choice" data-feature="quest-assignment">
          <div className="grid gap-1 px-2">
            <p className="flex flex-wrap items-baseline gap-x-1">
              <span>{CHOICE_WORDS[assignment.choice]}</span>
              {assignment.behind && <QuestLink quest={assignment.behind} onOpen={onOpenQuest} />}
            </p>
            <p className="text-xs text-muted wrap-anywhere">
              <bdi>{assignment.reason}</bdi>
            </p>
          </div>
        </ListGroup>
      )}
      {waitsFor && (
        <ListGroup label="Waits for" data-feature="quest-waiting">
          <p className="flex px-2">
            <QuestLink quest={waitsFor} onOpen={onOpenQuest} />
          </p>
        </ListGroup>
      )}
    </>
  );
}
