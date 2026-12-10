import { useState } from "react";
import { emptyPanel, type NextSteps } from "../empty-panels";
import { EmptyState } from "../empty-state";
import { IconButton } from "../icon-button";
import { ListGroup } from "../list-group";
import type { Loadable } from "../loadable";
import { Loaded } from "../loaded";
import { PanelBody } from "../panel-body";
import { ResultRow } from "../result-row";
import { StateLine } from "../state-line";
import type { TerminalRowView } from "./terminal-types";

type TerminalPickerProps = {
  terminals: Loadable<readonly TerminalRowView[]>;
  folders: readonly TerminalRowView[];
  isStarting: boolean;
  failure?: string;
  /** Absent where a project cannot be added from here. */
  onAddProject?: () => void;
  /** Set when this panel was opened from another. */
  onBack?: () => void;
  onAttach: (id: string) => void;
  onStart: (id: string) => void;
  onRetry: () => void;
};

export function TerminalPicker({ terminals, folders, isStarting, failure, onAddProject, onBack, onAttach, onStart, onRetry }: TerminalPickerProps) {
  const [isChoosingFolder, setIsChoosingFolder] = useState(false);
  const isEmpty = terminals.status === "ready" && terminals.data.length === 0;
  if (isEmpty && !failure && !isChoosingFolder) {
    const steps: NextSteps = {};
    if (folders.length === 0) steps["add-project"] = onAddProject;
    else steps["open-terminal"] = folders.length === 1 ? () => onStart(folders[0].id) : () => setIsChoosingFolder(true);
    return <EmptyState {...emptyPanel("terminals", steps)} isBusy={isStarting} onBack={onBack} />;
  }
  return (
    <PanelBody>
      {isEmpty && isChoosingFolder && (
        <span>
          <IconButton icon="back" label="Back" onClick={() => setIsChoosingFolder(false)} />
        </span>
      )}
      <ListGroup label="Terminals">
        <Loaded state={terminals} unavailable="Terminals are not reported yet" onRetry={onRetry}>
          {(rows) =>
            rows.length === 0 ? (
              <StateLine kind="note" text="No terminals yet" />
            ) : (
              rows.map((row) => <ResultRow key={row.id} icon="terminal" title={row.title} detail={row.detail} onClick={() => onAttach(row.id)} />)
            )
          }
        </Loaded>
      </ListGroup>
      <ListGroup label="Start in">
        {folders.length === 0 ? (
          <StateLine kind="note" text="No projects yet" />
        ) : (
          folders.map((folder) => (
            <ResultRow
              key={folder.id}
              icon="folder"
              title={folder.title}
              detail={<span className="wrap-anywhere">{folder.detail}</span>}
              disabled={isStarting}
              onClick={() => onStart(folder.id)}
            />
          ))
        )}
        {failure && <StateLine kind="error" text={failure} />}
      </ListGroup>
    </PanelBody>
  );
}
