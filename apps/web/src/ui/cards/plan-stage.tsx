import { Goblin } from "../goblin";
import { joinClasses } from "../join-classes";

type PlanStageProps = {
  title: string;
  detail: string;
  isMarked: boolean;
  onTakeNote?: () => void;
};

export function PlanStage({ title, detail, isMarked, onTakeNote }: PlanStageProps) {
  const body = (
    <>
      <Goblin persona="general" state="idle" size="md" />
      <span className="min-w-0 pt-1">
        <span className="block leading-snug font-semibold">
          <span className={joinClasses(isMarked && "bg-waiting/30")}>{title}</span>
        </span>
        <span className="block text-xs text-muted">{detail}</span>
      </span>
    </>
  );
  if (!onTakeNote) return <div className="flex w-full items-start gap-3">{body}</div>;
  return (
    <button
      type="button"
      onClick={onTakeNote}
      className="flex w-full items-start gap-3 rounded-control text-left transition-colors hover:bg-tint motion-reduce:transition-none"
    >
      {body}
    </button>
  );
}
