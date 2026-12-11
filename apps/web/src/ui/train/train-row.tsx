import { Icon } from "../../Icon";
import { CHECK_BLOCK_CLASSES, RESULT_WORDS } from "../check-result";
import { joinClasses } from "../join-classes";
import { QuestLink } from "../quests/quest-link";
import { RemoveButton } from "../remove-button";
import { StateLine } from "../state-line";
import { StateMark } from "../state-mark";
import { TrainReason } from "./train-reason";
import type { TrainRowView } from "./train-types";

type TrainRowProps = {
  row: TrainRowView;
  isRemoving: boolean;
  failure: string | null;
  onOpenQuest: (taskId: string) => void;
  onRemove: () => void;
};

export function TrainRow({ row, isRemoving, failure, onOpenQuest, onRemove }: TrainRowProps) {
  const title = row.quest.title ?? row.quest.taskId;
  return (
    <div role="group" aria-label={title} className="grid gap-1 border-t border-divider py-3 first:border-t-0">
      <div className="flex items-center gap-3">
        <span className="grid min-w-0 flex-1 justify-items-start">
          <QuestLink quest={row.quest} onOpen={onOpenQuest} />
          <span className="flex items-center gap-2 text-xs text-muted">
            <i role="img" aria-label={`Checks ${RESULT_WORDS[row.checks]}`} title={`Checks ${RESULT_WORDS[row.checks]}`} className={joinClasses("size-2 flex-none", CHECK_BLOCK_CLASSES[row.checks])} />
            {row.detail}
          </span>
        </span>
        {row.pullRequestUrl && (
          <a href={row.pullRequestUrl} target="_blank" rel="noreferrer" aria-label={`Pull request of ${title}`} title="Pull request" className="grid size-control-md flex-none place-items-center rounded-control text-muted hover:bg-tint hover:text-text">
            <Icon name="pull-request" />
          </a>
        )}
        {row.canRemove &&
          (isRemoving ? (
            <span role="status" className="flex-none text-muted">
              Removing
            </span>
          ) : (
            <RemoveButton label={`Remove ${title}`} onRemove={onRemove} />
          ))}
        <StateMark state={row.mark} />
      </div>
      {row.reason && <TrainReason reason={row.reason} />}
      {row.note && (
        <p className="text-xs text-muted wrap-anywhere">
          Retrying: <bdi>{row.note}</bdi>
        </p>
      )}
      {failure && (
        <div data-feature="merge-train-refused">
          <StateLine kind="error" text={failure} />
        </div>
      )}
    </div>
  );
}
