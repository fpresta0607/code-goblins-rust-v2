import { ListGroup } from "./list-group";
import { PanelBody } from "./panel-body";
import { ResultRow } from "./result-row";
import { StateLine } from "./state-line";

export type PickerRow = { id: string; title: string; detail: string };

type ProjectPickerProps = {
  projects: readonly PickerRow[];
  quests: readonly PickerRow[];
  onChoose: (id: string) => void;
};

export function ProjectPicker({ projects, quests, onChoose }: ProjectPickerProps) {
  return (
    <PanelBody>
      <ListGroup label="Projects">
        {projects.length === 0 ? (
          <StateLine kind="note" text="No projects yet" />
        ) : (
          projects.map((row) => <ResultRow key={row.id} icon="repo" title={row.title} detail={<span className="wrap-anywhere">{row.detail}</span>} onClick={() => onChoose(row.id)} />)
        )}
      </ListGroup>
      {quests.length > 0 && (
        <ListGroup label="Quests">
          {quests.map((row) => (
            <ResultRow key={row.id} icon="task" title={row.title} detail={row.detail} onClick={() => onChoose(row.id)} />
          ))}
        </ListGroup>
      )}
    </PanelBody>
  );
}
