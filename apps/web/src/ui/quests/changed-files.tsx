import { Icon } from "../../Icon";
import { ListGroup } from "../list-group";
import { StateLine } from "../state-line";
import type { EditsView } from "./edit-types";

type ChangedFilesProps = Pick<EditsView, "files" | "moreFiles" | "emptyNote" | "incomplete">;

export function ChangedFiles({ files, moreFiles, emptyNote, incomplete }: ChangedFilesProps) {
  return (
    <ListGroup label="Changes" data-feature="quest-edits">
      {files.map((file) => (
        <div key={file.id} className="flex flex-wrap items-baseline gap-x-3 gap-y-1 p-2">
          <span className="min-w-0 flex-1 font-mono text-xs break-all">
            <bdi>{file.path}</bdi>
          </span>
          <span className="text-xs text-muted">{file.lines}</span>
        </div>
      ))}
      {emptyNote && <StateLine kind="note" text={emptyNote} />}
      {moreFiles > 0 && <StateLine kind="note" text={`${moreFiles} more ${moreFiles === 1 ? "file" : "files"}`} />}
      {incomplete && (
        <div data-feature="quest-edits-incomplete" className="grid gap-1 p-2">
          <p className="flex items-center gap-2">
            <Icon name="alert" className="flex-none text-waiting" />
            Some changes are not listed
          </p>
          {incomplete.reason && (
            <p className="text-xs text-muted wrap-anywhere">
              <bdi>{incomplete.reason}</bdi>
            </p>
          )}
        </div>
      )}
    </ListGroup>
  );
}
