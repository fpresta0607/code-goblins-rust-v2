import { useState } from "react";
import { SetupProjectsCard, type SetupProject } from "../ui/cards/setup-projects-card";
import { SETUP_PROJECTS } from "./card-fixtures";
import { noop } from "./fixtures";

export function SetupProjectsFixture({ projects: initial = SETUP_PROJECTS }: { projects?: readonly SetupProject[] }) {
  const [projects, setProjects] = useState(initial);
  const addFolder = async (path: string) => {
    if (!path.startsWith("/")) throw new Error("project directory does not exist");
    const name = path.split("/").filter(Boolean).at(-1) ?? path;
    setProjects((current) => [...current, { id: name, name, path }]);
  };
  return <SetupProjectsCard projects={projects} onAddFolder={addFolder} onBack={noop} onContinue={noop} />;
}
