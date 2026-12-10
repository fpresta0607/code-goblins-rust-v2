import type { AttachmentNotice, DraftAttachment } from "../chat-attachments";
import { Icon } from "../Icon";
import { formatSize } from "./figure-format";
import { IconButton } from "./icon-button";
import { joinClasses } from "./join-classes";

type AttachmentListProps = {
  rows: readonly DraftAttachment[];
  notice: AttachmentNotice | null;
  onRemove: (key: string) => void;
};

export function AttachmentList({ rows, notice, onRemove }: AttachmentListProps) {
  if (rows.length === 0 && !notice) return null;
  return (
    <div data-feature="attachments" className="grid min-w-0 gap-1 px-1">
      {rows.length > 0 && (
        <ul role="list" aria-label="Attachments" className="grid min-w-0">
          {rows.map((row) => (
            <li key={row.key} className="flex min-w-0 items-center gap-2 text-sm">
              <Icon name={row.kind === "image" ? "image" : "file"} className="flex-none text-muted" />
              <span className="min-w-0 truncate text-text">{row.name}</span>
              <span className="flex-1 whitespace-nowrap text-muted">{row.id === null ? "Adding" : formatSize(row.bytes)}</span>
              <IconButton icon="close" label={`Remove ${row.name}`} onClick={() => onRemove(row.key)} />
            </li>
          ))}
        </ul>
      )}
      {notice && (
        <p role={notice.tone === "danger" ? "alert" : "status"} className={joinClasses("text-sm wrap-anywhere", notice.tone === "danger" ? "text-danger" : "text-muted")}>
          {notice.text}
        </p>
      )}
    </div>
  );
}
