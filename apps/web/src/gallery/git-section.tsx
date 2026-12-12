import type { ReactNode } from "react";
import { ChangeDetail } from "../ui/git/change-detail";
import { CommitDetail } from "../ui/git/commit-detail";
import { DeliveryForm } from "../ui/git/delivery-form";
import { GIT_SECTION_VIEWS, GIT_SECTIONS } from "../ui/git/git-sections";
import { GitList } from "../ui/git/git-list";
import type { ChangeRowView, HistoryRowView, OutcomeView } from "../ui/git/git-types";
import { IssueRow } from "../ui/git/issue-row";
import { ListControls } from "../ui/git/list-controls";
import { PullRequestPage } from "../ui/git/pull-request-page";
import { PullRequestRow } from "../ui/git/pull-request-row";
import { ready, type Loadable } from "../ui/loadable";
import { MenuButton } from "../ui/menu-button";
import { StateLine } from "../ui/state-line";
import { noop } from "./fixtures";
import { GallerySection } from "./gallery-section";
import { CHANGE_ROWS, COMMIT_FILES, FLOW_ROW, HISTORY_ROWS, ISSUE_ROWS, PULL_REQUEST_ROWS, SESSION_LINES, SESSION_NOTES, SESSION_ROW } from "./git-fixtures";
import { StateGrid } from "./state-grid";
import { StateTile } from "./state-tile";

const FAILED = { status: "error", message: "The controller did not answer" } as const;
const NOT_SERVED = { status: "unavailable" } as const;

type ListState = {
  changes?: Loadable<readonly ChangeRowView[]>;
  changesNote?: string;
  staleError?: string;
  delivery?: ReactNode;
  outcome?: OutcomeView;
  history?: Loadable<readonly HistoryRowView[]>;
};

const list = (detail: string, state: ListState) => (
  <StateTile isBare icon="repo" name="Git" detail={detail}>
    <GitList
      changes={state.changes ?? ready(CHANGE_ROWS)}
      changesNote={state.changesNote ?? null}
      staleError={state.staleError}
      selectedPath={SESSION_ROW.path}
      delivery={state.delivery}
      outcome={state.outcome ?? null}
      history={state.history ?? ready(HISTORY_ROWS)}
      selectedCommit={null}
      onSelectChange={noop}
      onSelectCommit={noop}
      onRetry={noop}
      onRetryHistory={noop}
    />
  </StateTile>
);

const CHIPS = {
  views: { label: "Views", choices: [{ id: "recent", label: "Recent" }, { id: "failing", label: "Failing checks" }], value: "recent", onChoose: noop },
  projects: { choices: [{ id: "atlas", label: "Atlas" }], value: null, onChoose: noop },
  states: { label: "State", choices: [{ id: "open", label: "Open" }, { id: "merged", label: "Merged" }, { id: "closed", label: "Closed" }], value: "open", onChoose: noop },
  whose: { label: "Whose", choices: [{ id: "all", label: "All" }, { id: "mine", label: "Mine" }, { id: "goblins", label: "Goblins'" }], value: "all", onChoose: noop },
} as const;

const PAGE = {
  row: PULL_REQUEST_ROWS[0],
  url: "https://github.com/acme/atlas/pull/48",
  deployUrl: null,
  branch: "goblins/export",
  author: "owner",
  description: <p>Streams the export in chunks so a large file never holds the whole response.</p>,
  quest: { taskId: "export", title: "Export speed" },
  checks: [
    { name: "test", result: "passed", url: "https://github.com/acme/atlas/actions/runs/1" },
    { name: "lint", result: "failed", url: null },
    { name: "deploy preview", result: "not_run", url: null },
  ],
  files: COMMIT_FILES,
  comments: [{ key: "c1", author: "outside-dev", age: "2h", ageLabel: "2 hours ago", body: <p>Looks right to me.</p> }],
} as const;

export function GitSection() {
  return (
    <GallerySection id="git" title="Git">
      <StateGrid title="Git tile sections">
        <StateTile icon="repo" name="Git" detail="section menu">
          <MenuButton isTitle label="Section" choices={GIT_SECTIONS.map((id) => ({ id, ...GIT_SECTION_VIEWS[id] }))} value="pull-requests" onChoose={noop}>
            Pull requests
          </MenuButton>
        </StateTile>
        <StateTile icon="pull-request" name="Git" detail="pull requests">
          <ListControls views={CHIPS.views} projects={CHIPS.projects} states={CHIPS.states} whose={CHIPS.whose} query="" onQuery={noop} />
          {PULL_REQUEST_ROWS.slice(0, 5).map((row, index) => (
            <PullRequestRow key={row.key} row={row} isActive={index === 0} onOpen={noop} />
          ))}
        </StateTile>
        <StateTile icon="pull-request" name="Git" detail="stale">
          <StateLine kind="error" text="GitHub's rate limit was reached, rows from 12 minutes ago" onRetry={noop} />
          {PULL_REQUEST_ROWS.slice(0, 2).map((row) => (
            <PullRequestRow key={row.key} row={row} isActive={false} onOpen={noop} />
          ))}
        </StateTile>
        <StateTile icon="issue" name="Git" detail="issues">
          {ISSUE_ROWS.map((row) => (
            <IssueRow key={row.key} row={row} />
          ))}
        </StateTile>
        <StateTile isBare icon="pull-request" name="Git" detail="pull request">
          <PullRequestPage page={ready(PAGE)} staleLine={null} notes={() => undefined} onOpenQuest={noop} onRetry={noop} />
        </StateTile>
        <StateTile isBare icon="pull-request" name="Git" detail="pull request failed">
          <PullRequestPage page={{ status: "error", message: "GitHub has no such pull request" }} staleLine={null} notes={() => undefined} onOpenQuest={noop} onRetry={noop} />
        </StateTile>
      </StateGrid>
      <StateGrid title="Git states">
        {list("commit", { delivery: <DeliveryForm step={{ kind: "commit", branch: null }} isBusy={false} onCommit={noop} onShip={noop} onMerge={noop} /> })}
        {list("ship", { changes: ready([]), delivery: <DeliveryForm step={{ kind: "ship", branch: "fix/login-timeout" }} isBusy={false} onCommit={noop} onShip={noop} onMerge={noop} /> })}
        {list("merge", {
          changes: ready([]),
          delivery: <DeliveryForm step={{ kind: "merge" }} isBusy={false} onCommit={noop} onShip={noop} onMerge={noop} />,
          outcome: { text: "Pull request opened", tone: "muted", url: "https://github.com/example/atlas/pull/42" },
        })}
        {list("outcome unknown", { changes: ready([]), outcome: { text: "Merge outcome unknown", tone: "danger", url: null } })}
        {list("delivery refused", {
          delivery: <DeliveryForm step={{ kind: "commit", branch: "fix/login-timeout" }} isBusy={false} failure="Changed since it was checked" onCommit={noop} onShip={noop} onMerge={noop} />,
        })}
        {list("history not served", { history: NOT_SERVED })}
        {list("not a repository", { changesNote: "Not a Git repository", history: ready([]) })}
        {list("loading", { changes: { status: "loading" }, history: { status: "loading" } })}
        {list("read failed", { staleError: FAILED.message })}
        {list("error", { changes: FAILED, history: FAILED })}
        <StateTile isBare icon="diff" name="Git" detail="diff">
          <ChangeDetail row={SESSION_ROW} note={null} lines={ready(SESSION_LINES)} boundary="Editing and notes are not reported yet" edit={null} onRetry={noop} />
        </StateTile>
        <StateTile isBare icon="diff" name="Git" detail="notes and editing">
          <ChangeDetail
            row={SESSION_ROW}
            note={null}
            lines={ready(SESSION_LINES)}
            boundary={null}
            edit={null}
            onEdit={noop}
            notes={{ byLine: SESSION_NOTES, selection: { line: 9 }, draft: "Log the expiry too", isBusy: false, onOpen: noop, onDraftChange: noop, onCancel: noop, onSend: noop }}
            onRetry={noop}
          />
        </StateTile>
        <StateTile isBare icon="diff" name="Git" detail="editing">
          <ChangeDetail
            row={SESSION_ROW}
            note={null}
            lines={ready(SESSION_LINES)}
            boundary={null}
            edit={{ content: ready("pub struct Session {\n    token: Token,\n}\n"), isBusy: false, failure: "file changed since it was read", onSave: noop, onCancel: noop, onRetry: noop }}
            onRetry={noop}
          />
        </StateTile>
        <StateTile isBare icon="diff" name="Git" detail="binary">
          <ChangeDetail row={FLOW_ROW} note="Binary file" lines={ready([])} boundary={null} edit={null} onRetry={noop} />
        </StateTile>
        <StateTile isBare icon="commit" name="Git" detail="commit">
          <CommitDetail row={HISTORY_ROWS[0]} files={ready(COMMIT_FILES)} onRetry={noop} />
        </StateTile>
      </StateGrid>
    </GallerySection>
  );
}
