import { CHECK_BLOCK_CLASSES, RESULT_WORDS } from "../check-result";
import { joinClasses } from "../join-classes";
import { DiffCounts } from "../stream/diff-counts";
import type { PullRequestRowView } from "./git-types";
import { HostedStateIcon } from "./hosted-state-icon";

type PullRequestRowProps = { row: PullRequestRowView; isActive: boolean; onOpen: () => void };

export function PullRequestRow({ row, isActive, onOpen }: PullRequestRowProps) {
  const checks = row.checks === null ? "no checks" : `checks ${RESULT_WORDS[row.checks]}`;
  return (
    <button
      type="button"
      aria-current={isActive || undefined}
      aria-label={`${row.title}, ${row.project} #${row.number}, ${row.state}, ${row.ageLabel}, ${checks}, ${row.additions} added, ${row.deletions} removed`}
      onClick={onOpen}
      className={joinClasses(
        "grid w-full grid-bars items-start gap-x-3 rounded-control px-2 py-3 text-left transition-colors hover:bg-tint motion-reduce:transition-none",
        isActive && "bg-tint",
      )}
    >
      <HostedStateIcon state={row.state} />
      <span className="grid min-w-0 gap-1">
        <span className="line-clamp-2 leading-snug font-medium wrap-anywhere">{row.title}</span>
        <span className="flex min-w-0 flex-wrap items-center gap-x-2 text-xs text-muted">
          <span>{row.project}</span>
          <span className="font-mono">#{row.number}</span>
          <DiffCounts added={row.additions} removed={row.deletions} />
        </span>
      </span>
      <span className="grid justify-items-end gap-1 text-xs text-muted">
        <span title={row.ageLabel}>{row.age}</span>
        {row.checks !== null && <i title={checks} className={joinClasses("mt-1 size-2 flex-none", CHECK_BLOCK_CLASSES[row.checks])} />}
      </span>
    </button>
  );
}
