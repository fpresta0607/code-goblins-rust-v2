import { Icon } from "../Icon";
import { emptyPanel } from "../ui/empty-panels";
import { EmptyState } from "../ui/empty-state";
import { ProjectPicker } from "../ui/project-picker";
import { GitBrowser } from "./git-browser";
import { projectChoices } from "./project-choices";
import { useShell } from "./shell-context";
import { StatusLine } from "./status-line";
import { TileFrame } from "./tile-frame";
import type { GitSelection } from "./tile-layout";

export function GitTile({ tileId, projectId, selection }: { tileId: string; projectId: string | null; selection: GitSelection | null }) {
  const { projects, crewSources, tiles, addProject } = useShell();
  const project = projects.find((candidate) => candidate.id === projectId);
  if (project) return <GitBrowser key={project.id} tileId={tileId} project={project} selection={selection} />;
  return (
    <TileFrame tileId={tileId} data-feature="git" lead={<Icon name="repo" />} name="Git">
      {projectId === null ? (
        <ProjectPicker
          {...projectChoices(projects, crewSources.tasks)}
          onAddProject={addProject}
          onBack={tiles.backFrom(tileId)}
          onChoose={(id) => tiles.choose(tileId, { kind: "git", projectId: id, selection: null })}
        />
      ) : crewSources.isFresh ? (
        <EmptyState {...emptyPanel("project-gone", { "pick-project": () => tiles.choose(tileId, { kind: "git", projectId: null, selection: null }) })} />
      ) : (
        <StatusLine text="Looking for this project" className="p-4" />
      )}
    </TileFrame>
  );
}
