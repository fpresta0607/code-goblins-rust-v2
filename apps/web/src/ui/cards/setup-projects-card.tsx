import { useId, type HTMLAttributes } from "react";
import { Icon } from "../../Icon";
import { DialogueFrame } from "../dialogue-frame";
import { Keycap } from "../keycap";
import { StateLine } from "../state-line";
import { TextButton } from "../text-button";
import { CardFoot } from "./card-foot";
import { CardHeader } from "./card-header";
import { RadioOption } from "./radio-option";

export type SetupProject = { id: string; name: string; path: string };

type SetupProjectsCardProps = Pick<HTMLAttributes<HTMLDivElement>, "data-feature"> & {
  projects: readonly SetupProject[];
  selectedId: string | null;
  folder: string | null;
  isBusy?: boolean;
  failure?: string;
  onSelect: (id: string) => void;
  onFolderChange: (folder: string | null) => void;
  onAddFolder: () => void;
  onBack: () => void;
  onContinue: () => void;
};

export function SetupProjectsCard({
  projects,
  selectedId,
  folder,
  isBusy = false,
  failure,
  onSelect,
  onFolderChange,
  onAddFolder,
  onBack,
  onContinue,
  "data-feature": feature,
}: SetupProjectsCardProps) {
  const labelId = useId();
  return (
    <DialogueFrame data-feature={feature} className="w-setup max-w-full">
      <CardHeader persona="ceo" title="Next, your projects" meta="2 of 3" />
      <div className="grid gap-1">
        {projects.length === 0 ? (
          <StateLine kind="note" text="No projects yet" />
        ) : (
          <div role="radiogroup" aria-labelledby={labelId} className="grid gap-1">
            <span id={labelId} className="text-xs text-muted">
              CEO's project
            </span>
            {projects.map((project) => (
              <RadioOption key={project.id} label={project.name} hint={project.path} isChecked={project.id === selectedId} onSelect={() => onSelect(project.id)} />
            ))}
          </div>
        )}
        {folder === null ? (
          <button
            type="button"
            onClick={() => onFolderChange("")}
            className="flex w-full items-center gap-3 rounded-control p-3 text-left transition-colors hover:bg-tint motion-reduce:transition-none"
          >
            <Icon name="plus" className="text-muted" />
            Add a folder
          </button>
        ) : (
          <form
            onSubmit={(event) => {
              event.preventDefault();
              onAddFolder();
            }}
            className="field-frame flex items-center gap-1 rounded-control bg-sunk p-1"
          >
            <input
              autoFocus
              aria-label="Folder path"
              placeholder="Folder path"
              value={folder}
              onChange={(event) => onFolderChange(event.target.value)}
              onKeyDown={(event) => {
                if (event.key === "Escape") onFolderChange(null);
              }}
              className="min-w-0 flex-1 bg-transparent px-2 text-text placeholder:text-muted"
            />
            <TextButton disabled={!folder.trim() || isBusy} onClick={onAddFolder}>
              Add
            </TextButton>
          </form>
        )}
        {failure && <StateLine kind="error" text={failure} />}
      </div>
      <CardFoot>
        <TextButton onClick={onBack}>Back</TextButton>
        <span className="flex-1" />
        <Keycap disabled={selectedId === null} onClick={onContinue}>
          Continue
        </Keycap>
      </CardFoot>
    </DialogueFrame>
  );
}
