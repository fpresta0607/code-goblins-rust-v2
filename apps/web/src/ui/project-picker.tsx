import { emptyPanel } from "./empty-panels";
import { EmptyState } from "./empty-state";
import { ListGroup } from "./list-group";
import { PanelBody } from "./panel-body";
import { ResultRow } from "./result-row";
import { StateLine } from "./state-line";

export type PickerRow = { id: string; title: string; detail: string };

type ProjectPickerProps = {
  projects: readonly PickerRow[];
  quests: readonly PickerRow[];
  /** Absent where a project cannot be added from here. */
  onAddProject?: () => void;
  /** Set when this panel was opened from another. */
  onBack?: () => void;
  onChoose: (id: string) => void;
};

export function ProjectPicker({ projects, quests, onAddProject, onBack, onChoose }: ProjectPickerProps) {
  if (projects.length === 0 && quests.length === 0) return <EmptyState {...emptyPanel("projects", { "add-project": onAddProject })} onBack={onBack} />;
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
