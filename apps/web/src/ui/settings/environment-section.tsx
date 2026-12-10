import { useState } from "react";
import { Icon } from "../../Icon";
import type { EnvironmentScope, InstalledAgent, ProjectRef } from "../../settings-api";
import { AccountLine } from "../cards/account-line";
import { emptyPanel } from "../empty-panels";
import { EmptyState } from "../empty-state";
import { failureMessage, type Loadable } from "../loadable";
import { Loaded } from "../loaded";
import { ScopePicker } from "../scope-picker";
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
  const agentChoices = agents.map((agent) => ({ id: agent.id, name: agent.name }));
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

  const isEmpty = environment.status === "ready" && environment.data.variables.length === 0 && environment.data.requests.length === 0 && editing === null;

  return (
    <>
      {isServed && <ScopePicker projects={projects.status === "ready" ? projects.data : []} scope={scope} onChange={changeScope} />}
      {isEmpty && <EmptyState {...emptyPanel("variables", { "add-variable": () => open(NEW_VARIABLE) })} />}
      <Loaded state={environment} unavailable="Variables are not reported yet" onRetry={onRetry}>
        {(view) =>
          isEmpty ? null : (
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
    </>
  );
}
