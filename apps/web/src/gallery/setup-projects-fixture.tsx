import { useState } from "react";
import { SetupProjectsCard, type SetupProject } from "../ui/cards/setup-projects-card";
import { SETUP_PROJECTS } from "./card-fixtures";
import { noop } from "./fixtures";

type SetupProjectsFixtureProps = { projects?: readonly SetupProject[]; initialId?: string | null; failure?: string };

export function SetupProjectsFixture({ projects: initial = SETUP_PROJECTS, initialId = null, failure }: SetupProjectsFixtureProps) {
  const [projects, setProjects] = useState(initial);
  const [selectedId, setSelectedId] = useState(initialId);
  const [folder, setFolder] = useState<string | null>(null);
  const addFolder = () => {
    const name = folder?.split("/").filter(Boolean).at(-1);
    if (!folder || !name) return;
    setProjects((current) => [...current, { id: name, name, path: folder }]);
    setFolder(null);
  };
  return (
    <SetupProjectsCard
      projects={projects}
      selectedId={selectedId}
      folder={folder}
      failure={failure}
      onSelect={setSelectedId}
      onFolderChange={setFolder}
      onAddFolder={addFolder}
      onBack={noop}
      onContinue={noop}
    />
  );
}
