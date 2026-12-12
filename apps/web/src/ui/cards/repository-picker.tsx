import type { Folder, FolderEntry } from "../../folders-api";
import { Keycap } from "../keycap";
import type { Loadable } from "../loadable";
import { Loaded } from "../loaded";
import { StateLine } from "../state-line";
import { TextButton } from "../text-button";
import { TextField } from "../text-field";
import { CardFoot } from "./card-foot";
import { CheckOption } from "./check-option";

export type RepositoryPickerProps = {
  folder: Folder;
  repositories: Loadable<readonly FolderEntry[]>;
  isAllAdded: boolean;
  ticked: ReadonlySet<string>;
  newName: string;
  isBusy: boolean;
  failure?: string;
  onToggle: (path: string) => void;
  onNewNameChange: (name: string) => void;
  onAdd: () => void;
  onStart: () => void;
  onDone: () => void;
  onChoose: () => void;
  onRetry?: () => void;
  onBack: () => void;
};

export function RepositoryPicker({
  folder,
  repositories,
  isAllAdded,
  ticked,
  newName,
  isBusy,
  failure,
  onToggle,
  onNewNameChange,
  onAdd,
  onStart,
  onDone,
  onChoose,
  onRetry,
  onBack,
}: RepositoryPickerProps) {
  const listed = repositories.status === "ready" ? repositories.data : null;
  const isEmpty = listed?.length === 0 && !isAllAdded;
  const count = listed?.filter((row) => ticked.has(row.path)).length ?? 0;
  const shouldStart = isEmpty && newName.trim().length > 0;
  return (
    <>
      <p className="font-semibold wrap-anywhere">{folder.shown}</p>
      <div data-feature="first-run-repositories" className="-m-1 grid min-h-0 content-start gap-1 overflow-y-auto p-1">
        <Loaded state={repositories} unavailable="Folders are not reported yet" onRetry={onRetry}>
          {(rows) => {
            if (isAllAdded) return <StateLine kind="note" text="All added" />;
            if (rows.length === 0) {
              return (
                <>
                  <StateLine kind="note" text="No projects here" />
                  <TextField autoFocus icon="plus" label="Project name" maxLength={100} value={newName} onChange={onNewNameChange} onEnter={onStart} />
                </>
              );
            }
            return rows.map((repository) => <CheckOption key={repository.path} label={repository.name} isChecked={ticked.has(repository.path)} onToggle={() => onToggle(repository.path)} />);
          }}
        </Loaded>
      </div>
      {failure && <StateLine kind="error" text={failure} />}
      <CardFoot>
        <TextButton onClick={onBack}>Back</TextButton>
        <span className="flex-1" />
        <TextButton disabled={isBusy} onClick={onChoose}>
          Choose another
        </TextButton>
        {listed && count === 0 && !shouldStart && (
          <Keycap autoFocus={!isEmpty} disabled={isBusy} onClick={onDone}>
            Continue
          </Keycap>
        )}
        {shouldStart && (
          <Keycap disabled={isBusy} onClick={onStart}>
            Start a project
          </Keycap>
        )}
        {count > 0 && (
          <Keycap autoFocus disabled={isBusy} onClick={onAdd}>
            {count === 1 ? "Add 1 project" : `Add ${count} projects`}
          </Keycap>
        )}
      </CardFoot>
    </>
  );
}
