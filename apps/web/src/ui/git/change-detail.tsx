import { displayGitPath } from "../../shell/git-model";
import { FileActions } from "./file-actions";
import { IconButton } from "../icon-button";
import { joinClasses } from "../join-classes";
import type { Loadable } from "../loadable";
import { Loaded } from "../loaded";
import { StateLine } from "../state-line";
import { DiffCounts } from "../stream/diff-counts";
import { LETTER_TONES } from "./change-row";
import { DiffLines, type NoteControls } from "./diff-lines";
import { FileEditor } from "./file-editor";
import type { ChangeRowView, DiffLine, ReviewFile } from "./git-types";

export type EditControls = { content: Loadable<string>; isBusy: boolean; failure?: string; onSave: (content: string) => void; onCancel: () => void; onRetry: () => void };

type ChangeDetailProps = {
  projectId?: string;
  folder?: string;
  readFile?: ReviewFile;
  revision?: string;
  row: ChangeRowView;
  note: string | null;
  lines: Loadable<readonly DiffLine[]>;
  boundary: string | null;
  edit: EditControls | null;
  onEdit?: () => void;
  notes?: NoteControls;
  failure?: string;
  onRetry: () => void;
};

export function ChangeDetail({ projectId, folder, readFile, revision, row, note, lines, boundary, edit, onEdit, notes, failure, onRetry }: ChangeDetailProps) {
  const displayed = displayGitPath(row.path);
  return (
    <div className="grid content-start gap-3 px-4 pt-2 pb-6">
      <div className="flex min-h-control-md items-center gap-2">
        <span title={row.word} className={joinClasses("w-icon-lg flex-none text-center font-mono font-semibold", LETTER_TONES[row.tone])}>
          {row.letter}
        </span>
        <h3 className="min-w-0 flex-1 font-semibold wrap-anywhere">{displayed}</h3>
        {row.added !== undefined && (
          <span className="flex-none text-xs">
            <DiffCounts added={row.added} removed={row.removed} />
          </span>
        )}
        {onEdit && !edit && <IconButton icon="edit" label="Edit" onClick={onEdit} />}
      </div>
      {projectId && folder && !edit && row.letter !== "D" && !row.path.endsWith("/") && (
        <FileActions projectId={projectId} folder={folder} path={row.path} />
      )}
      {boundary && <StateLine kind="note" text={boundary} />}
      {failure && <StateLine kind="error" text={failure} />}
      {edit ? (
        <Loaded state={edit.content} unavailable="Files are not reported yet" onRetry={edit.onRetry}>
          {(content) => <FileEditor path={displayed} content={content} isBusy={edit.isBusy} failure={edit.failure} onSave={edit.onSave} onCancel={edit.onCancel} />}
        </Loaded>
      ) : note ? (
        <StateLine kind="note" text={note} />
      ) : (
        <Loaded state={lines} unavailable="Changes are not reported yet" onRetry={onRetry}>
          {(shown) => (shown.length === 0 ? <StateLine kind="note" text="Empty file" /> : <DiffLines key={revision} readFile={readFile} path={row.path} label={`Changes to ${displayed}`} lines={shown} notes={notes} />)}
        </Loaded>
      )}
    </div>
  );
}
