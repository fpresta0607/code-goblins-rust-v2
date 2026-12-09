import { joinClasses } from "../join-classes";
import { DiffCounts } from "../stream/diff-counts";
import type { ChangeRowView } from "./git-types";

export const LETTER_TONES = { add: "text-working", remove: "text-danger", change: "text-muted" } as const;

type ChangeRowProps = { row: ChangeRowView; isActive: boolean; onClick: () => void };

export function ChangeRow({ row, isActive, onClick }: ChangeRowProps) {
  const counts = row.added === undefined ? "" : `, ${row.added} added, ${row.removed ?? 0} removed`;
  return (
    <button
      type="button"
      aria-current={isActive || undefined}
      aria-label={`${row.name}, ${row.word}${counts}`}
      onClick={onClick}
      className={joinClasses(
        "flex w-full items-center gap-3 rounded-control p-2 text-left transition-colors hover:bg-tint motion-reduce:transition-none",
        isActive && "bg-tint",
      )}
    >
      <span title={row.word} className={joinClasses("w-icon-lg flex-none text-center font-mono font-semibold", LETTER_TONES[row.tone])}>
        {row.letter}
      </span>
      <span className="min-w-0 flex-1">
        <span className="block leading-snug wrap-anywhere">{row.name}</span>
        {row.folder && <span className="block text-xs text-muted wrap-anywhere">{row.folder}</span>}
      </span>
      {row.added !== undefined && (
        <span className="flex-none text-xs">
          <DiffCounts added={row.added} removed={row.removed} />
        </span>
      )}
    </button>
  );
}
