import { useState } from "react";
import { Icon } from "../../Icon";
import type { EnvironmentScope, InstalledAgent, ProjectRef } from "../../settings-api";
import { AccountLine } from "../cards/account-line";
import { FactList } from "../cards/fact-list";
import { ListGroup } from "../list-group";
import { failureMessage, type Loadable } from "../loadable";
import { Loaded } from "../loaded";
import { Pick } from "../pick";
import { StateLine } from "../state-line";
import { TextButton } from "../text-button";
import type { EnvironmentView, VariableDraft } from "./settings-types";
import { VariableForm } from "./variable-form";
import { VariableRow } from "./variable-row";

/** The form that adds a variable. A real name is never empty. */
const NEW_VARIABLE = "";

type Editing = { name: string; failure?: string; isSeeded: boolean };

type EnvironmentSectionProps = {
  projects: Loadable<readonly ProjectRef[]>;
  environment: Loadable<EnvironmentView>;
  scope: EnvironmentScope;
  /** Installed agents, to name who receives a variable and to limit it to some. */
  agents: readonly InstalledAgent[];
  /** What the last failed removal said. */
  failure?: string;
  /** The variable whose form starts open, with what its last save said. */
  seededForm?: { name: string; failure?: string };
  onScopeChange: (scope: EnvironmentScope) => void;
  onSave: (draft: VariableDraft) => Promise<void>;
  onRemove: (name: string) => void;
  onRetry: () => void;
};

/** Variables for all projects or for one. A project shows its own and, marked, the ones it gets from all projects. */
export function EnvironmentSection({ projects, environment, scope, agents, failure, seededForm, onScopeChange, onSave, onRemove, onRetry }: EnvironmentSectionProps) {
  const [editing, setEditing] = useState<Editing | null>(seededForm ? { ...seededForm, isSeeded: true } : null);
  const [isSaving, setIsSaving] = useState(false);
  const isServed = environment.status !== "unavailable";
  const agentChoices = agents.map((agent) => ({ id: agent.id, name: agent.name, iconUrl: agent.icon_url }));
  const agentNames = Object.fromEntries(agents.map((agent) => [agent.id, agent.name]));
  const open = (name: string) => setEditing({ name, isSeeded: false });
  const changeScope = (next: EnvironmentScope) => {
    setEditing(null);
    onScopeChange(next);
  };
  const save = (draft: VariableDraft) => {
    setIsSaving(true);
    onSave(draft)
      .then(
        () => setEditing(null),
        (error: unknown) => setEditing((current) => current && { ...current, failure: `Not saved: ${failureMessage(error)}` }),
      )
      .finally(() => setIsSaving(false));
  };
  const formProps = { agents: agentChoices, failure: editing?.failure, isBusy: isSaving, shouldFocus: editing?.isSeeded === false, onSave: save, onCancel: () => setEditing(null) };

  return (
    <ListGroup label="Environment">
      {isServed && (
        <FactList facts={[{ icon: "shield", text: "Kept in your keychain, handed to an agent when its session starts, never written to chats, logs or the repository." }]} />
      )}
      <div role="group" aria-label="Scope" className={isServed ? "flex flex-wrap gap-1" : "hidden"}>
        <Pick lead={<Icon name="globe" />} label="Scope" value="All projects" isActive={scope.kind === "all_projects"} onClick={() => changeScope({ kind: "all_projects" })} />
        {projects.status === "ready" &&
          projects.data.map((project) => (
            <Pick
              key={project.id}
              lead={<Icon name="repo" />}
              label="Scope"
              value={project.name}
              isActive={scope.kind === "project" && scope.project_id === project.id}
              onClick={() => changeScope({ kind: "project", project_id: project.id })}
            />
          ))}
      </div>
      <Loaded state={environment} unavailable="Variables are not reported yet" onRetry={onRetry}>
        {(view) => (
          <>
            {view.requests.map((request) => (
              <div key={request.name} className="grid gap-1">
                <AccountLine
                  lead={
                    <span role="img" aria-label="waiting" className="mx-1 grid size-icon-lg flex-none place-items-center text-waiting">
                      <Icon name="alert" />
                    </span>
                  }
                  name={request.name}
                  detail={`${request.quest} is waiting`}
                >
                  <TextButton aria-label={`Add ${request.name}`} onClick={() => open(request.name)}>
                    Add
                  </TextButton>
                </AccountLine>
                {editing?.name === request.name && <VariableForm {...formProps} name={request.name} isSecret isSecretOnly hasStoredValue={false} agentIds={[]} />}
              </div>
            ))}
            {view.variables.length === 0 && view.requests.length === 0 && <StateLine kind="note" text="No variables yet" />}
            {view.variables.map((variable) => (
              <div key={variable.name} className="grid gap-1">
                <VariableRow variable={variable} agentNames={agentNames} onChange={() => open(variable.name)} onRemove={() => onRemove(variable.name)} />
                {editing?.name === variable.name && (
                  <VariableForm
                    {...formProps}
                    name={variable.name}
                    plainValue={variable.is_secret ? undefined : variable.value}
                    isSecret={variable.is_secret}
                    hasStoredValue
                    agentIds={variable.agent_ids}
                  />
                )}
              </div>
            ))}
            {editing?.name === NEW_VARIABLE ? (
              <VariableForm {...formProps} isSecret={false} hasStoredValue={false} agentIds={[]} />
            ) : (
              <AccountLine lead={<Icon name="plus" className="mx-1 size-icon-lg text-muted" />} name="Add a variable" onSelect={() => open(NEW_VARIABLE)} />
            )}
          </>
        )}
      </Loaded>
      {failure && <StateLine kind="error" text={failure} />}
    </ListGroup>
  );
}
