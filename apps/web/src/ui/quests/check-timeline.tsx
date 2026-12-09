import { resultsTally } from "../check-result";
import { Goblin } from "../goblin";
import { joinClasses } from "../join-classes";
import { LoadLine } from "../load-line";
import { CheckRow } from "./check-row";
import type { QuestStageView } from "./quest-types";

type CheckTimelineProps = {
  stage: QuestStageView;
  openCheckId: string | null;
  onToggleCheck: (id: string) => void;
  onRetry: () => void;
};

export function CheckTimeline({ stage, openCheckId, onToggleCheck, onRetry }: CheckTimelineProps) {
  const { checks } = stage;
  return (
    <div role="group" aria-label={`${stage.name} checks`} data-feature="quest-checks" className="grid">
      <div className="flex items-center gap-3">
        <Goblin persona={stage.persona} state="idle" size="sm" className={joinClasses(!stage.isReached && "opacity-60")} />
        <span className="leading-snug font-semibold">{stage.name}</span>
        {stage.goblin && <span className="text-xs text-muted">{stage.goblin}</span>}
        {checks.status === "ready" && <span className="text-xs text-muted">{resultsTally(checks.data)}</span>}
      </div>
      {checks.status === "ready" ? (
        checks.data.length > 0 && (
          <ol className="grid">
            {checks.data.map((check, index) => (
              <CheckRow
                key={check.id}
                check={check}
                isOpen={check.id === openCheckId}
                isLast={index === checks.data.length - 1}
                isNextReached={checks.data[index + 1]?.result !== "not_run"}
                onToggle={() => onToggleCheck(check.id)}
              />
            ))}
          </ol>
        )
      ) : (
        <div className="flex gap-3">
          <span className="w-portrait-sm flex-none" />
          <LoadLine state={checks} unavailable="Checks are not reported yet" onRetry={onRetry} />
        </div>
      )}
    </div>
  );
}
