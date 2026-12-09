import type { ReactNode } from "react";
import { ListGroup } from "../list-group";
import type { Loadable } from "../loadable";
import { Loaded } from "../loaded";
import { PanelBody } from "../panel-body";
import { ResultRow } from "../result-row";
import { StateLine } from "../state-line";
import { ChangeRow } from "./change-row";
import type { ChangeRowView, HistoryRowView, OutcomeView } from "./git-types";
import { OutcomeLine } from "./outcome-line";

type GitListProps = {
  changes: Loadable<readonly ChangeRowView[]>;
  changesNote: string | null;
  staleError?: string;
  selectedPath: string | null;
  delivery: ReactNode;
  outcome: OutcomeView | null;
  history: Loadable<readonly HistoryRowView[]>;
  selectedCommit: string | null;
  onSelectChange: (path: string) => void;
  onSelectCommit: (id: string) => void;
  onRetry: () => void;
  onRetryHistory: () => void;
};

export function GitList({ changes, changesNote, staleError, selectedPath, delivery, outcome, history, selectedCommit, onSelectChange, onSelectCommit, onRetry, onRetryHistory }: GitListProps) {
  return (
    <PanelBody>
      {staleError && <StateLine kind="error" text={staleError} onRetry={onRetry} />}
      <ListGroup label="Changes">
        {changesNote ? (
          <StateLine kind="note" text={changesNote} />
        ) : (
          <Loaded state={changes} unavailable="Changes are not reported yet" onRetry={onRetry}>
            {(rows) =>
              rows.length === 0 ? (
                <StateLine kind="note" text="No changes" />
              ) : (
                rows.map((row) => <ChangeRow key={row.path} row={row} isActive={row.path === selectedPath} onClick={() => onSelectChange(row.path)} />)
              )
            }
          </Loaded>
        )}
      </ListGroup>
      {delivery}
      {outcome && <OutcomeLine outcome={outcome} />}
      <ListGroup label="History" data-feature="git-history">
        <Loaded state={history} unavailable="History is not reported yet" onRetry={onRetryHistory}>
          {(rows) =>
            rows.length === 0 ? (
              <StateLine kind="note" text="No commits yet" />
            ) : (
              rows.map((row) => (
                <ResultRow
                  key={row.id}
                  icon="commit"
                  title={row.subject}
                  detail={
                    <>
                      <span className="font-mono">{row.shortId}</span>
                      <span>{row.author}</span>
                      <span>{row.age}</span>
                    </>
                  }
                  isActive={row.id === selectedCommit}
                  aria-current={row.id === selectedCommit || undefined}
                  onClick={() => onSelectCommit(row.id)}
                />
              ))
            )
          }
        </Loaded>
      </ListGroup>
    </PanelBody>
  );
}
