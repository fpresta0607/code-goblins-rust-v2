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
  onAttach: (id: string) => void;
  onStart: (id: string) => void;
  onRetry: () => void;
};

export function TerminalPicker({ terminals, folders, isStarting, failure, onAttach, onStart, onRetry }: TerminalPickerProps) {
  return (
    <PanelBody>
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
