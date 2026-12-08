import { useState } from "react";
import { Icon } from "../../Icon";
import { DialogueFrame } from "../dialogue-frame";
import { Keycap } from "../keycap";
import { failureMessage } from "../loadable";
import { StateLine } from "../state-line";
import { TextButton } from "../text-button";
import { AccountLine } from "./account-line";
import { CardFoot } from "./card-foot";
import { CardHeader } from "./card-header";

/** A project Goblins already knows. */
export type SetupProject = { id: string; name: string; path: string };

type SetupProjectsCardProps = {
  projects: readonly SetupProject[];
  /** Adds the folder the owner typed. Rejects with the reason when it was not added. */
  onAddFolder: (path: string) => Promise<void>;
  onBack: () => void;
  onContinue: () => void;
};

/** The projects Goblins knows, and a field to add a folder. Continuing needs at least one: the CEO works from a project. */
export function SetupProjectsCard({ projects, onAddFolder, onBack, onContinue }: SetupProjectsCardProps) {
  const [folder, setFolder] = useState<string | null>(null);
  const [isAdding, setIsAdding] = useState(false);
  const [failure, setFailure] = useState("");

  const add = () => {
    if (folder === null || !folder.trim() || isAdding) return;
    setIsAdding(true);
    setFailure("");
    onAddFolder(folder).then(
      () => setFolder(null),
      (error: unknown) => setFailure(failureMessage(error)),
    ).finally(() => setIsAdding(false));
  };

  return (
    <DialogueFrame className="w-setup max-w-full">
      <CardHeader persona="ceo" title="Next, your projects" meta="2 of 3" />
      <div className="grid gap-1">
        {projects.length === 0 && <StateLine kind="note" text="No projects yet" />}
        {projects.map((project) => (
          <AccountLine key={project.id} lead={<Icon name="folder" className="mx-1 size-icon-lg text-muted" />} name={project.name} detail={project.path} />
        ))}
        {folder === null ? (
          <button
            type="button"
            onClick={() => setFolder("")}
            className="flex w-full items-center gap-3 rounded-control p-3 text-left transition-colors hover:bg-tint motion-reduce:transition-none"
          >
            <Icon name="plus" className="text-muted" />
            Add a folder
          </button>
        ) : (
          <form
            onSubmit={(event) => {
              event.preventDefault();
              add();
            }}
            className="field-frame flex items-center gap-1 rounded-control bg-sunk p-1"
          >
            <input
              autoFocus
              aria-label="Folder path"
              placeholder="Folder path"
              value={folder}
              onChange={(event) => setFolder(event.target.value)}
              onKeyDown={(event) => {
                if (event.key === "Escape") setFolder(null);
              }}
              className="min-w-0 flex-1 bg-transparent px-2 text-text placeholder:text-muted"
            />
            <TextButton disabled={!folder.trim() || isAdding} onClick={add}>
              Add
            </TextButton>
          </form>
        )}
        {failure && <StateLine kind="error" text={failure} />}
      </div>
      <CardFoot>
        <TextButton onClick={onBack}>Back</TextButton>
        <span className="flex-1" />
        <Keycap disabled={projects.length === 0} onClick={onContinue}>
          Continue
        </Keycap>
      </CardFoot>
    </DialogueFrame>
  );
}
