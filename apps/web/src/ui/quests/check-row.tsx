import { CHECK_BLOCK_CLASSES, type CheckResult } from "../check-result";
import { joinClasses } from "../join-classes";
import { CheckEvidence } from "./check-evidence";
import type { QuestCheckView } from "./quest-types";

const RESULT_CLASSES: Readonly<Record<CheckResult, string>> = { passed: "text-working", failed: "text-danger", not_run: "text-muted" };
const LINE_CLASSES = "block w-full text-left";

type CheckRowProps = {
  check: QuestCheckView;
  isOpen: boolean;
  isLast: boolean;
  isNextReached: boolean;
  onToggle: () => void;
};

export function CheckRow({ check, isOpen, isLast, isNextReached, onToggle }: CheckRowProps) {
  const hasRun = check.result !== "not_run";
  const line = (
    <>
      <span className="flex items-baseline gap-3 leading-snug">
        <span className={joinClasses("min-w-0 flex-1 font-semibold", !hasRun && "text-muted")}>{check.name}</span>
        <span className={joinClasses("flex-none", RESULT_CLASSES[check.result])}>{check.resultText}</span>
      </span>
      <span className="block text-xs text-muted">{check.byline}</span>
    </>
  );
  return (
    <li className="flex gap-3">
      <span aria-hidden="true" className="flex w-portrait-sm flex-none flex-col items-center">
        <i className="stage-rail h-3" data-reached={hasRun} />
        <i
          className={joinClasses(
            "size-3 flex-none transition-colors motion-reduce:transition-none",
            CHECK_BLOCK_CLASSES[check.result],
            isOpen && "outline-2 outline-offset-2 outline-focus",
          )}
        />
        {!isLast && <i className="stage-rail flex-1" data-reached={isNextReached} />}
      </span>
      <div className="min-w-0 flex-1 pt-2 pb-3">
        {check.evidence ? (
          <button type="button" aria-expanded={isOpen} onClick={onToggle} className={joinClasses(LINE_CLASSES, "rounded-control")}>
            {line}
          </button>
        ) : (
          <div className={LINE_CLASSES}>{line}</div>
        )}
        {isOpen && check.evidence && <CheckEvidence evidence={check.evidence} />}
      </div>
    </li>
  );
}
