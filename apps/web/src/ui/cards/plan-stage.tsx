import type { PlanMark } from "../../plan-notes";
import { Goblin } from "../goblin";
import { joinClasses } from "../join-classes";
import { NoteNumber } from "./note-number";

type PlanStageProps = {
  title: string;
  detail: string;
  marks: readonly PlanMark[];
  onTakeNote?: () => void;
  onGoToNote?: (number: number) => void;
};

export function PlanStage({ title, detail, marks, onTakeNote, onGoToNote }: PlanStageProps) {
  const body = (
    <>
      <Goblin persona="general" state="idle" size="md" />
      <span className="min-w-0 pt-1">
        <span className="block leading-snug font-semibold">
          <span className={joinClasses(marks.length > 0 && "bg-waiting/30")}>{title}</span>
        </span>
        <span className="block text-xs text-muted">{detail}</span>
      </span>
    </>
  );
  return (
    <div className="flex w-full items-start gap-1">
      {onTakeNote ? (
        <button
          type="button"
          onClick={onTakeNote}
          className="flex min-w-0 items-start gap-3 rounded-control text-left transition-colors hover:bg-tint motion-reduce:transition-none"
        >
          {body}
        </button>
      ) : (
        <div className="flex min-w-0 items-start gap-3">{body}</div>
      )}
      {marks.map((mark) => (
        <NoteNumber
          key={mark.number}
          number={mark.number}
          isFocused={mark.isFocused}
          onPress={mark.isWriting || !onGoToNote ? undefined : () => onGoToNote(mark.number)}
          className="mt-1"
        />
      ))}
    </div>
  );
}
