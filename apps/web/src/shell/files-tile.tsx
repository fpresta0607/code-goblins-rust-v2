import { Icon } from "../Icon";
import { ProjectPicker } from "../ui/project-picker";
import { FilesBrowser } from "./files-browser";
import { projectChoices } from "./project-choices";
import { useShell } from "./shell-context";
import { StatusLine } from "./status-line";
import { TileFrame } from "./tile-frame";

export function FilesTile({ tileId, projectId, path }: { tileId: string; projectId: string | null; path: string | null }) {
  const { projects, crewSources, tiles } = useShell();
  const project = projects.find((candidate) => candidate.id === projectId);
  if (project) return <FilesBrowser key={project.id} tileId={tileId} project={project} path={path} />;
  return (
    <TileFrame tileId={tileId} data-feature="files" lead={<Icon name="folder" />} name="Files">
      {projectId === null ? (
        <ProjectPicker {...projectChoices(projects, crewSources.tasks)} onChoose={(id) => tiles.choose(tileId, { kind: "files", projectId: id, path: null })} />
      ) : (
        <StatusLine text={crewSources.isFresh ? "This project is gone" : "Looking for this project"} className="p-4" />
      )}
    </TileFrame>
  );
}
