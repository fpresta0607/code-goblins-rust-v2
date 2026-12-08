import { Icon } from "../../Icon";
import { DialogueFrame } from "../dialogue-frame";
import { Keycap } from "../keycap";
import { TextButton } from "../text-button";
import { CardFoot } from "./card-foot";
import { CardHeader } from "./card-header";
import { CheckOption } from "./check-option";

export type SetupProject = { id: string; name: string; path: string; isChecked: boolean };

type SetupProjectsCardProps = {
  projects: readonly SetupProject[];
  onToggle: (id: string) => void;
  onAddFolder: () => void;
  onBack: () => void;
  onContinue: () => void;
};

export function SetupProjectsCard({ projects, onToggle, onAddFolder, onBack, onContinue }: SetupProjectsCardProps) {
  return (
    <DialogueFrame>
      <CardHeader persona="ceo" title="Next, your projects" meta="2 of 3" />
      <div className="grid gap-1">
        {projects.map((project) => (
          <CheckOption key={project.id} label={project.name} hint={project.path} isChecked={project.isChecked} onToggle={() => onToggle(project.id)} />
        ))}
        <button
          type="button"
          onClick={onAddFolder}
          className="flex w-full items-center gap-3 rounded-control p-3 text-left transition-colors hover:bg-tint motion-reduce:transition-none"
        >
          <Icon name="plus" className="text-muted" />
          Add a folder
        </button>
      </div>
      <CardFoot>
        <TextButton onClick={onBack}>Back</TextButton>
        <span className="flex-1" />
        <Keycap onClick={onContinue}>Continue</Keycap>
      </CardFoot>
    </DialogueFrame>
  );
}
