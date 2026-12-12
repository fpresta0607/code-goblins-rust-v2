import { displayGitPath } from "../../shell/git-model";
import type { Loadable } from "../loadable";
import { Loaded } from "../loaded";
import { StateLine } from "../state-line";
import { DiffLines } from "./diff-lines";
import type { FileDiffView, HistoryRowView, ReviewFile } from "./git-types";

type CommitDetailProps = { readFile?: ReviewFile; row: HistoryRowView; files: Loadable<readonly FileDiffView[]>; onRetry: () => void };

export function CommitDetail({ row, files, readFile, onRetry }: CommitDetailProps) {
  return (
    <div className="grid content-start gap-3 px-4 pt-2 pb-6">
      <div className="grid gap-1">
        <h3 className="font-semibold wrap-anywhere">{row.subject}</h3>
        <p className="flex flex-wrap gap-x-2 text-xs text-muted">
          <span className="font-mono">{row.shortId}</span>
          <span>{row.author}</span>
          <span>{row.age}</span>
        </p>
      </div>
      <Loaded state={files} unavailable="History is not reported yet" onRetry={onRetry}>
        {(list) =>
          list.length === 0 ? (
            <StateLine kind="note" text="No file changes" />
          ) : (
            list.map((file) => (
              <div key={file.path} className="grid gap-1">
                <span className="font-mono text-xs leading-relaxed text-muted wrap-anywhere">{displayGitPath(file.path)}</span>
                {file.note ? <StateLine kind="note" text={file.note} /> : <DiffLines label={`Changes to ${displayGitPath(file.path)}`} lines={file.lines} path={file.path} readFile={readFile} />}
              </div>
            ))
          )
        }
      </Loaded>
    </div>
  );
}
