import type { ReactNode } from "react";
import { Icon } from "../../Icon";
import { displayGitPath } from "../../shell/git-model";
import { CHECK_BLOCK_CLASSES, RESULT_WORDS, type CheckResult } from "../check-result";
import { joinClasses } from "../join-classes";
import { ListGroup } from "../list-group";
import type { Loadable } from "../loadable";
import { Loaded } from "../loaded";
import { QuestLink } from "../quests/quest-link";
import type { QuestLinkView } from "../quests/edit-types";
import { StateLine } from "../state-line";
import { DiffCounts } from "../stream/diff-counts";
import { DiffLines, type NoteControls } from "./diff-lines";
import type { FileDiffView, PullRequestRowView, ReviewFile } from "./git-types";
import { HostedStateIcon } from "./hosted-state-icon";

export type PullRequestPageView = {
  row: PullRequestRowView;
  url: string;
  deployUrl: string | null;
  branch: string;
  author: string | null;
  description: ReactNode | null;
  quest: QuestLinkView | null;
  checks: readonly { name: string; result: CheckResult; url: string | null }[];
  files: readonly FileDiffView[] | null;
  comments: readonly { key: string; author: string; age: string; ageLabel: string; body: ReactNode }[];
};

type PullRequestPageProps = {
  page: Loadable<PullRequestPageView>;
  staleLine: string | null;
  notes: (path: string) => NoteControls | undefined;
  readFile?: ReviewFile;
  noteFailure?: string;
  onOpenQuest: (taskId: string) => void;
  onRetry: () => void;
};

export function PullRequestPage({ page, staleLine, notes, readFile, noteFailure, onOpenQuest, onRetry }: PullRequestPageProps) {
  return (
    <div data-feature="pull-request-page" className="grid content-start gap-4 px-4 pt-2 pb-6">
      {staleLine && <StateLine kind="error" text={staleLine} onRetry={onRetry} />}
      <Loaded state={page} unavailable="Pull requests are not reported yet" onRetry={onRetry}>
        {(shown) => (
          <>
            <div className="grid grid-bars items-start gap-x-3">
              <HostedStateIcon state={shown.row.state} />
              <div className="grid min-w-0 gap-1">
                <h3 className="leading-snug font-semibold wrap-anywhere">{shown.row.title}</h3>
                <p className="flex min-w-0 flex-wrap items-center gap-x-2 text-xs text-muted">
                  <span>{shown.row.project}</span>
                  <span className="font-mono">#{shown.row.number}</span>
                  <span className="font-mono wrap-anywhere">{shown.branch}</span>
                  {shown.author && <span>{shown.author}</span>}
                  <span title={shown.row.ageLabel}>{shown.row.age}</span>
                  <DiffCounts added={shown.row.additions} removed={shown.row.deletions} />
                </p>
                {shown.quest && (
                  <p className="flex min-w-0 items-center gap-2 text-sm">
                    <Icon name="task" className="flex-none text-muted" />
                    <QuestLink quest={shown.quest} onOpen={onOpenQuest} />
                  </p>
                )}
              </div>
              <a href={shown.url} target="_blank" rel="noreferrer" aria-label="Open on GitHub" title="Open on GitHub" className="grid size-control-md place-items-center rounded-control text-muted hover:bg-tint hover:text-text">
                <Icon name="external" />
              </a>
            </div>
            <ListGroup label="Description">{shown.description ?? <StateLine kind="note" text="No description" />}</ListGroup>
            <ListGroup label="Checks">
              {shown.checks.length === 0 ? (
                <StateLine kind="note" text="No checks" />
              ) : (
                shown.checks.map((check, index) => (
                  <p key={`${check.name}-${index}`} className="flex min-h-control-md items-center gap-3">
                    <i role="img" aria-label={RESULT_WORDS[check.result]} title={RESULT_WORDS[check.result]} className={joinClasses("size-2 flex-none", CHECK_BLOCK_CLASSES[check.result])} />
                    <span className="min-w-0 flex-1 wrap-anywhere">{check.name}</span>
                    {check.url && (
                      <a href={check.url} target="_blank" rel="noreferrer" aria-label={`Open ${check.name}`} title={`Open ${check.name}`} className="grid size-control-md flex-none place-items-center rounded-control text-muted hover:bg-tint hover:text-text">
                        <Icon name="external" />
                      </a>
                    )}
                  </p>
                ))
              )}
            </ListGroup>
            <ListGroup label="Deploy">
              {shown.deployUrl ? (
                <a href={shown.deployUrl} target="_blank" rel="noreferrer" className="inline-flex min-h-control-md items-center gap-2 text-action hover:underline">
                  Open deploy <Icon name="external" />
                </a>
              ) : <StateLine kind="note" text="Deploy unavailable" />}
            </ListGroup>
            <ListGroup label="Changes">
              {noteFailure && <StateLine kind="error" text={noteFailure} />}
              {shown.files === null ? (
                <StateLine kind="note" text="Changes are not reported" />
              ) : shown.files.length === 0 ? (
                <StateLine kind="note" text="No file changes" />
              ) : (
                shown.files.map((file) => (
                  <div key={file.path} className="grid gap-1">
                    <span className="font-mono text-xs leading-relaxed text-muted wrap-anywhere">{displayGitPath(file.path)}</span>
                    {file.note ? <StateLine kind="note" text={file.note} /> : <DiffLines label={`Changes to ${displayGitPath(file.path)}`} lines={file.lines} notes={notes(file.path)} path={file.path} readFile={readFile} />}
                  </div>
                ))
              )}
            </ListGroup>
            <ListGroup label="Comments">
              {shown.comments.length === 0 ? (
                <StateLine kind="note" text="No comments" />
              ) : (
                shown.comments.map((comment) => (
                  <div key={comment.key} className="grid gap-2 border-t border-divider py-3 first:border-t-0">
                    <p className="flex items-center gap-2 text-xs text-muted">
                      <span className="font-semibold text-text">{comment.author}</span>
                      <span title={comment.ageLabel}>{comment.age}</span>
                    </p>
                    {comment.body}
                  </div>
                ))
              )}
            </ListGroup>
          </>
        )}
      </Loaded>
    </div>
  );
}
