import { useState } from "react";
import { SetupProjectsCard } from "../ui/cards/setup-projects-card";
import { SETUP_PROJECTS } from "./card-fixtures";
import { noop } from "./fixtures";

export function SetupProjectsFixture() {
  const [projects, setProjects] = useState(SETUP_PROJECTS);
  const toggle = (id: string) =>
    setProjects((current) => current.map((project) => (project.id === id ? { ...project, isChecked: !project.isChecked } : project)));
  return <SetupProjectsCard projects={projects} onToggle={toggle} onAddFolder={noop} onBack={noop} onContinue={noop} />;
}
