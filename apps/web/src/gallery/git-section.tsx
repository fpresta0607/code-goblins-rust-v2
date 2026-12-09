import type { ReactNode } from "react";
import { ChangeDetail } from "../ui/git/change-detail";
import { CommitDetail } from "../ui/git/commit-detail";
import { DeliveryForm } from "../ui/git/delivery-form";
import { GitList } from "../ui/git/git-list";
import type { ChangeRowView, HistoryRowView, OutcomeView } from "../ui/git/git-types";
import { ready, type Loadable } from "../ui/loadable";
import { noop } from "./fixtures";
import { GallerySection } from "./gallery-section";
import { CHANGE_ROWS, COMMIT_FILES, FLOW_ROW, HISTORY_ROWS, SESSION_LINES, SESSION_NOTES, SESSION_ROW } from "./git-fixtures";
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

export function GitSection() {
  return (
    <GallerySection id="git" title="Git">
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
            notes={{ byLine: SESSION_NOTES, openLine: 9, draft: "Log the expiry too", isBusy: false, onOpen: noop, onDraftChange: noop, onSend: noop }}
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
