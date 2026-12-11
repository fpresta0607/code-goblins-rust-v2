import { Icon } from "../../Icon";
import type { IssueRowView } from "./git-types";
import { HostedStateIcon } from "./hosted-state-icon";

export function IssueRow({ row }: { row: IssueRowView }) {
  const comments = `${row.comments} ${row.comments === 1 ? "comment" : "comments"}`;
  return (
    <a
      href={row.url}
      target="_blank"
      rel="noreferrer"
      aria-label={`${row.title}, ${row.project} #${row.number}, ${row.state}, ${row.ageLabel}, ${comments}${row.labels.length > 0 ? `, ${row.labels.join(", ")}` : ""}`}
      className="grid w-full grid-bars items-start gap-x-3 rounded-control px-2 py-3 text-left text-text no-underline transition-colors hover:bg-tint motion-reduce:transition-none"
    >
      <HostedStateIcon state={row.state} isIssue />
      <span className="grid min-w-0 gap-1">
        <span className="line-clamp-2 leading-snug font-medium wrap-anywhere">{row.title}</span>
        <span className="flex min-w-0 flex-wrap items-center gap-x-2 text-xs text-muted">
          <span>{row.project}</span>
          <span className="font-mono">#{row.number}</span>
          {row.labels.map((label) => (
            <span key={label} className="text-text">
              {label}
            </span>
          ))}
        </span>
      </span>
      <span className="grid justify-items-end gap-1 text-xs text-muted">
        <span title={row.ageLabel}>{row.age}</span>
        {row.comments > 0 && (
          <span title={comments} className="flex items-center gap-1">
            <Icon name="comment" />
            {row.comments}
          </span>
        )}
      </span>
    </a>
  );
}
