import { useId } from "react";
import { Icon } from "../../Icon";
import { Keycap } from "../keycap";
import { StateLine } from "../state-line";
import { TextButton } from "../text-button";
import { CardFoot } from "./card-foot";
import { RadioOption } from "./radio-option";
import type { SetupProject } from "./setup-projects-card";

export type ProjectChoiceProps = {
  projects: readonly SetupProject[];
  selectedId: string | null;
  failure?: string;
  onSelect: (id: string) => void;
  onAddMore: () => void;
  onBack: () => void;
  onContinue: () => void;
};

export function ProjectChoice({ projects, selectedId, failure, onSelect, onAddMore, onBack, onContinue }: ProjectChoiceProps) {
  const labelId = useId();
  return (
    <>
      <div className="-m-1 grid min-h-0 content-start gap-1 overflow-y-auto p-1">
        <div role="radiogroup" aria-labelledby={labelId} className="grid gap-1">
          <span id={labelId} className="text-xs text-muted">
            CEO's project
          </span>
          {projects.map((project) => (
            <RadioOption key={project.id} label={project.name} isChecked={project.id === selectedId} onSelect={() => onSelect(project.id)} />
          ))}
        </div>
        <button type="button" onClick={onAddMore} className="flex w-full items-center gap-3 rounded-control p-3 text-left transition-colors hover:bg-tint motion-reduce:transition-none">
          <Icon name="plus" className="text-muted" />
          Add more
        </button>
      </div>
      {failure && <StateLine kind="error" text={failure} />}
      <CardFoot>
        <TextButton onClick={onBack}>Back</TextButton>
        <span className="flex-1" />
        <Keycap disabled={selectedId === null} onClick={onContinue}>
          Continue
        </Keycap>
      </CardFoot>
    </>
  );
}
