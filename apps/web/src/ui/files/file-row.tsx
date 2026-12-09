import { Icon } from "../../Icon";
import { joinClasses } from "../join-classes";
import type { FileRowView } from "./file-types";

type FileRowProps = { row: FileRowView; isActive: boolean; onClick: () => void };

export function FileRow({ row, isActive, onClick }: FileRowProps) {
  return (
    <button
      type="button"
      aria-current={isActive || undefined}
      onClick={onClick}
      className={joinClasses(
        "flex w-full items-center gap-3 rounded-control p-2 text-left transition-colors hover:bg-tint motion-reduce:transition-none",
        isActive && "bg-tint",
      )}
    >
      <Icon name={row.icon} className="mx-1 flex-none text-muted" />
      <span className="min-w-0 flex-1">
        <span className="block leading-snug wrap-anywhere">{row.name}</span>
        {row.folder && <span className="block text-xs text-muted wrap-anywhere">{row.folder}</span>}
      </span>
      {row.hint && <span className="flex-none text-xs text-muted">{row.hint}</span>}
    </button>
  );
}
