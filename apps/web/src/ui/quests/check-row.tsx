import { CHECK_BLOCK_CLASSES, type CheckResult } from "../check-result";
import { joinClasses } from "../join-classes";
import { CheckEvidence } from "./check-evidence";
import type { QuestCheckView } from "./quest-types";

const ROW_CLASSES = "flex w-full items-center gap-3 rounded-control p-2 text-left";
const RESULT_CLASSES: Readonly<Record<CheckResult, string>> = { passed: "text-working", failed: "text-danger", not_run: "text-muted" };

type CheckRowProps = {
  check: QuestCheckView;
  isOpen: boolean;
  onToggle: () => void;
};

export function CheckRow({ check, isOpen, onToggle }: CheckRowProps) {
  const content = (
    <>
      <i aria-hidden="true" className={joinClasses("mx-1 size-2 flex-none", CHECK_BLOCK_CLASSES[check.result])} />
      <span className="min-w-0">
        <span className="block leading-snug font-semibold">{check.name}</span>
        <span className="block font-mono text-xs text-muted">{check.commit ? `${check.ranBy} on ${check.commit}` : check.ranBy}</span>
      </span>
      <span className={joinClasses("ml-auto flex-none pl-2", RESULT_CLASSES[check.result])}>{check.resultText}</span>
    </>
  );
  if (!check.evidence) return <div className={ROW_CLASSES}>{content}</div>;
  return (
    <>
      <button
        type="button"
        aria-expanded={isOpen}
        onClick={onToggle}
        className={joinClasses(ROW_CLASSES, "transition-colors hover:bg-tint motion-reduce:transition-none", isOpen && "bg-tint")}
      >
        {content}
      </button>
      {isOpen && <CheckEvidence evidence={check.evidence} />}
    </>
  );
}
