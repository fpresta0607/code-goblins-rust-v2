import { useState } from "react";
import { Icon } from "../../Icon";
import { canWaitFor, movedStage, ROLE_NAMES, ROLE_PERSONAS, rolesFor, withDependency, withNewStage, withStage, withoutStage, type PlanGraph } from "../../plan-graph";
import { Goblin } from "../goblin";
import { IconButton } from "../icon-button";
import { Keycap } from "../keycap";
import { Pick } from "../pick";
import { RemoveButton } from "../remove-button";
import { StateLine } from "../state-line";
import { TextButton } from "../text-button";
import { TextField } from "../text-field";
import { CardFoot } from "./card-foot";
import { CheckOption } from "./check-option";

const TITLE_MAX_LENGTH = 128;
const RULE_MAX_LENGTH = 512;
const INSTRUCTION_ROWS = 4;

type PlanEditorProps = {
  title: string;
  graph: PlanGraph;
  storedStageIds: readonly string[];
  projects: readonly { id: string; name: string }[];
  isBusy: boolean;
  isChanged: boolean;
  failure?: string;
  onChange: (graph: PlanGraph) => void;
  onCancel: () => void;
  onSave: () => void;
};

export function PlanEditor({ title, graph, storedStageIds, projects, isBusy, isChanged, failure, onChange, onCancel, onSave }: PlanEditorProps) {
  const [addedId, setAddedId] = useState<string | null>(null);
  const projectName = (id: string) => projects.find((project) => project.id === id)?.name ?? id;
  const addStage = () => {
    const next = withNewStage(graph, projects.at(0)?.id);
    setAddedId(next.stages.at(-1)?.id ?? null);
    onChange(next);
  };
  return (
    <div data-feature="plan-edit" className="h-full min-h-0 overflow-auto">
      <div className="grid content-start gap-4 px-6 pt-2 pb-6 text-md leading-relaxed">
        <h3 className="text-lg font-semibold">{title}</h3>
        <section aria-label="Rules" className="grid gap-2">
          <h4 className="font-semibold">Rules</h4>
          {graph.rules.map((rule, index) => (
            <div key={index} className="flex items-center gap-1">
              <div className="min-w-0 flex-1">
                <TextField
                  icon="shield"
                  label={`Rule ${index + 1}`}
                  placeholder="Rule"
                  maxLength={RULE_MAX_LENGTH}
                  value={rule}
                  onChange={(text) => onChange({ ...graph, rules: graph.rules.map((current, at) => (at === index ? text : current)) })}
                />
              </div>
              <RemoveButton label={`Remove rule ${index + 1}`} onRemove={() => onChange({ ...graph, rules: graph.rules.filter((_, at) => at !== index) })} />
            </div>
          ))}
          <div>
            <TextButton onClick={() => onChange({ ...graph, rules: [...graph.rules, ""] })}>Add rule</TextButton>
          </div>
        </section>
        <ol aria-label="Stages" className="grid gap-6">
          {graph.stages.map((stage, index) => {
            const number = index + 1;
            const isStored = storedStageIds.includes(stage.id);
            const waits = graph.stages.filter((other) => other.id !== stage.id && (stage.depends_on.includes(other.id) || canWaitFor(graph, stage.id, other.id)));
            return (
              <li key={stage.id} className="grid gap-2">
                <div className="flex items-center gap-1">
                  <div className="min-w-0 flex-1">
                    <TextField
                      icon="task"
                      label={`Stage ${number} title`}
                      placeholder="Stage title"
                      maxLength={TITLE_MAX_LENGTH}
                      autoFocus={stage.id === addedId}
                      value={stage.title}
                      onChange={(text) => onChange(withStage(graph, stage.id, { title: text }))}
                    />
                  </div>
                  <IconButton icon="arrow-up" label="Move up" disabled={index === 0} onClick={() => onChange(movedStage(graph, stage.id, -1))} />
                  <IconButton icon="arrow-down" label="Move down" disabled={number === graph.stages.length} onClick={() => onChange(movedStage(graph, stage.id, 1))} />
                  <RemoveButton label={`Remove ${stage.title.trim() || "stage"}`} onRemove={() => onChange(withoutStage(graph, stage.id))} />
                </div>
                {isStored || projects.length < 2 ? (
                  <span className="text-xs text-muted">{projectName(stage.project_id)}</span>
                ) : (
                  <div role="group" aria-label={`Stage ${number} project`} className="flex flex-wrap gap-1">
                    {projects.map((project) => (
                      <Pick
                        key={project.id}
                        lead={<Icon name="repo" />}
                        label="Project"
                        value={project.name}
                        isActive={project.id === stage.project_id}
                        onClick={() => onChange(withStage(graph, stage.id, { project_id: project.id }))}
                      />
                    ))}
                  </div>
                )}
                <div role="group" aria-label={`Stage ${number} role`} className="flex flex-wrap gap-1">
                  {rolesFor(stage.role).map((role) => (
                    <Pick
                      key={role}
                      lead={<Goblin persona={ROLE_PERSONAS[role]} state="idle" size="sm" />}
                      label="Role"
                      value={ROLE_NAMES[role]}
                      isActive={role === stage.role}
                      onClick={() => onChange(withStage(graph, stage.id, { role }))}
                    />
                  ))}
                </div>
                {waits.length > 0 && (
                  <div role="group" aria-label={`Stage ${number} waits for`} className="grid gap-1">
                    <span className="text-xs text-muted">Waits for</span>
                    {waits.map((other) => {
                      const isWaiting = stage.depends_on.includes(other.id);
                      return (
                        <CheckOption
                          key={other.id}
                          label={other.title.trim() || other.id}
                          isChecked={isWaiting}
                          onToggle={() => onChange(withDependency(graph, stage.id, other.id, !isWaiting))}
                        />
                      );
                    })}
                  </div>
                )}
                <div className="field-frame rounded-control bg-sunk">
                  <textarea
                    aria-label={`Stage ${number} instruction`}
                    placeholder="Instruction"
                    rows={INSTRUCTION_ROWS}
                    value={stage.instruction}
                    onChange={(event) => onChange(withStage(graph, stage.id, { instruction: event.target.value }))}
                    className="block w-full resize-y bg-transparent p-3 text-text placeholder:text-muted"
                  />
                </div>
              </li>
            );
          })}
        </ol>
        <div>
          <TextButton onClick={addStage}>Add stage</TextButton>
        </div>
        {failure && <StateLine kind="error" text={failure} />}
        <CardFoot>
          <TextButton disabled={isBusy} onClick={onCancel}>
            Cancel
          </TextButton>
          <Keycap icon="check" disabled={isBusy || !isChanged} onClick={onSave}>
            Save
          </Keycap>
        </CardFoot>
      </div>
    </div>
  );
}
