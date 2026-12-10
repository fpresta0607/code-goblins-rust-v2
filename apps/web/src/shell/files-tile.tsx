import { Icon } from "../Icon";
import { emptyPanel } from "../ui/empty-panels";
import { EmptyState } from "../ui/empty-state";
import { ProjectPicker } from "../ui/project-picker";
import { FilesBrowser } from "./files-browser";
import { projectChoices } from "./project-choices";
import { useShell } from "./shell-context";
import { StatusLine } from "./status-line";
import { TileFrame } from "./tile-frame";

export function FilesTile({ tileId, projectId, path }: { tileId: string; projectId: string | null; path: string | null }) {
  const { projects, crewSources, tiles, addProject } = useShell();
  const project = projects.find((candidate) => candidate.id === projectId);
  if (project) return <FilesBrowser key={project.id} tileId={tileId} project={project} path={path} />;
  return (
    <TileFrame tileId={tileId} data-feature="files" lead={<Icon name="folder" />} name="Files">
      {projectId === null ? (
        <ProjectPicker
          {...projectChoices(projects, crewSources.tasks)}
          onAddProject={addProject}
          onBack={tiles.backFrom(tileId)}
          onChoose={(id) => tiles.choose(tileId, { kind: "files", projectId: id, path: null })}
        />
      ) : crewSources.isFresh ? (
        <EmptyState {...emptyPanel("project-gone", { "pick-project": () => tiles.choose(tileId, { kind: "files", projectId: null, path: null }) })} />
      ) : (
        <StatusLine text="Looking for this project" className="p-4" />
      )}
    </TileFrame>
  );
}
