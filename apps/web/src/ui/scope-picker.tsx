import { Icon } from "../Icon";
import type { EnvironmentScope, ProjectRef } from "../settings-api";
import { Pick } from "./pick";

type ScopePickerProps = {
  projects: readonly ProjectRef[];
  scope: EnvironmentScope;
  onChange: (scope: EnvironmentScope) => void;
};

/** Where a section's settings apply: all projects, or one of them. */
export function ScopePicker({ projects, scope, onChange }: ScopePickerProps) {
  return (
    <div role="group" aria-label="Scope" className="flex flex-wrap gap-1">
      <Pick lead={<Icon name="globe" />} label="Scope" value="All projects" isActive={scope.kind === "all_projects"} onClick={() => onChange({ kind: "all_projects" })} />
      {projects.map((project) => (
        <Pick
          key={project.id}
          lead={<Icon name="repo" />}
          label="Scope"
          value={project.name}
          isActive={scope.kind === "project" && scope.project_id === project.id}
          onClick={() => onChange({ kind: "project", project_id: project.id })}
        />
      ))}
    </div>
  );
}
