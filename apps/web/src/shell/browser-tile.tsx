import { Icon } from "../Icon";
import { ProjectPicker } from "../ui/project-picker";
import { BrowserView } from "./browser-view";
import { projectChoices } from "./project-choices";
import { useShell } from "./shell-context";
import { StatusLine } from "./status-line";
import { TileFrame } from "./tile-frame";

export function BrowserTile({ tileId, projectId }: { tileId: string; projectId: string | null }) {
  const { projects, crewSources, tiles } = useShell();
  const project = projects.find((candidate) => candidate.id === projectId);
  if (project) return <BrowserView key={project.id} tileId={tileId} project={project} />;
  return (
    <TileFrame tileId={tileId} data-feature="browser" lead={<Icon name="globe" />} name="Browser">
      {projectId === null ? (
        <ProjectPicker {...projectChoices(projects, crewSources.tasks)} onChoose={(id) => tiles.choose(tileId, { kind: "browser", projectId: id })} />
      ) : (
        <StatusLine text={crewSources.isFresh ? "This project is gone" : "Looking for this project"} className="p-4" />
      )}
    </TileFrame>
  );
}
