import { Icon } from "../../Icon";
import type { DiffRow } from "../../line-diff";
import { ACTION_ROW_CLASSES, actionRowClasses } from "./action-row";
import { DiffBlock } from "./diff-block";
import { DiffCounts } from "./diff-counts";

type ShowChangeProps = {
  path: string;
  added: number;
  removed: number;
  rows: readonly DiffRow[];
  onOpen?: () => void;
};

export function ShowChange({ path, added, removed, rows, onOpen }: ShowChangeProps) {
  const head = (
    <>
      <Icon name="diff" className="flex-none text-muted" />
      <span className="min-w-0 font-mono text-xs leading-relaxed wrap-anywhere">{path}</span>
      <span className="ml-auto pl-2 font-mono text-xs leading-relaxed">
        <DiffCounts added={added} removed={removed} />
      </span>
    </>
  );
  return (
    <div className="grid grid-cols-1 gap-1">
      {onOpen ? (
        <button type="button" aria-label={`Open ${path}`} onClick={onOpen} className={actionRowClasses(false)}>
          {head}
        </button>
      ) : (
        <div className={ACTION_ROW_CLASSES}>{head}</div>
      )}
      <DiffBlock path="" label={`Changes to ${path}`} rows={rows} />
    </div>
  );
}
