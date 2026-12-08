import type { GoblinActivity } from "../sprite-layout";
import { goblinActivity, workingLineText, type WorkingPhase } from "../working-phase";
import { WorkingGoblin } from "./working-goblin";

const WORD_CLASSES = {
  working: "text-muted",
  compacting: "text-compacting",
  retrying: "text-waiting",
  stopping: "text-muted",
} as const;

/** Without an activity the goblin shows what the phase alone says: it thinks while working. */
export function WorkingLine({ phase, activity }: { phase: WorkingPhase; activity?: GoblinActivity }) {
  const { word, note } = workingLineText(phase);
  // The goblin is named for what the turn is doing, so the words beside it are not read a second time.
  return (
    <div role="status" className="flex min-h-control-md items-center gap-3">
      <WorkingGoblin activity={activity ?? goblinActivity(phase.kind)} label={note ? `${word}, ${note}` : word} />
      <span aria-hidden="true" className={`text-sm ${WORD_CLASSES[phase.kind]}`}>
        {word}
      </span>
      {note && (
        <span aria-hidden="true" className="text-xs text-muted">
          {note}
        </span>
      )}
    </div>
  );
}
