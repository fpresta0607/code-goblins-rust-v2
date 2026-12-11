import { Icon } from "../Icon";
import { emptyPanel } from "../ui/empty-panels";
import { EmptyState } from "../ui/empty-state";
import type { GitSection } from "../ui/git/git-sections";
import { ProjectPicker } from "../ui/project-picker";
import { GitBrowser } from "./git-browser";
import { GitIssues } from "./git-issues";
import { GitPullRequests } from "./git-pull-requests";
import { GitSectionMenu } from "./git-section-menu";
import { GitTrain } from "./git-train";
import { projectChoices } from "./project-choices";
import { useShell } from "./shell-context";
import { StatusLine } from "./status-line";
import { TileFrame } from "./tile-frame";
import type { GitSelection } from "./tile-layout";

type GitTileProps = { tileId: string; section: GitSection; projectId: string | null; selection: GitSelection | null };

export function GitTile({ tileId, section, projectId, selection }: GitTileProps) {
  if (section === "pull-requests") return <GitPullRequests tileId={tileId} selection={selection?.kind === "pull-request" ? selection : null} />;
  if (section === "merge-train") return <GitTrain tileId={tileId} />;
  if (section === "issues") return <GitIssues tileId={tileId} />;
  return <GitChanges tileId={tileId} projectId={projectId} selection={selection} />;
}

function GitChanges({ tileId, projectId, selection }: Omit<GitTileProps, "section">) {
  const { projects, crewSources, tiles, addProject } = useShell();
  const project = projects.find((candidate) => candidate.id === projectId);
  if (project) return <GitBrowser key={project.id} tileId={tileId} project={project} selection={selection?.kind === "pull-request" ? null : selection} />;
  const pick = (id: string | null) => tiles.open({ kind: "git", section: "changes", projectId: id, selection: null }, tileId);
  return (
    <TileFrame tileId={tileId} data-feature="git" lead={<Icon name="repo" />} name="Git" heading={<GitSectionMenu tileId={tileId} section="changes" />}>
      {projectId === null ? (
        <ProjectPicker {...projectChoices(projects, crewSources.tasks)} onAddProject={addProject} onBack={tiles.backFrom(tileId)} onChoose={pick} />
      ) : crewSources.isFresh ? (
        <EmptyState {...emptyPanel("project-gone", { "pick-project": () => pick(null) })} />
      ) : (
        <StatusLine text="Looking for this project" className="p-4" />
      )}
    </TileFrame>
  );
}
