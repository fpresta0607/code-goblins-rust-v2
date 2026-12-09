import { Icon } from "../Icon";
import { ProjectPicker } from "../ui/project-picker";
import { GitBrowser } from "./git-browser";
import { projectChoices } from "./project-choices";
import { useShell } from "./shell-context";
import { StatusLine } from "./status-line";
import { TileFrame } from "./tile-frame";
import type { GitSelection } from "./tile-layout";

export function GitTile({ tileId, projectId, selection }: { tileId: string; projectId: string | null; selection: GitSelection | null }) {
  const { projects, crewSources, tiles } = useShell();
  const project = projects.find((candidate) => candidate.id === projectId);
  if (project) return <GitBrowser key={project.id} tileId={tileId} project={project} selection={selection} />;
  return (
    <TileFrame tileId={tileId} data-feature="git" lead={<Icon name="repo" />} name="Git">
      {projectId === null ? (
        <ProjectPicker {...projectChoices(projects, crewSources.tasks)} onChoose={(id) => tiles.choose(tileId, { kind: "git", projectId: id, selection: null })} />
      ) : (
        <StatusLine text={crewSources.isFresh ? "This project is gone" : "Looking for this project"} className="p-4" />
      )}
    </TileFrame>
  );
}
