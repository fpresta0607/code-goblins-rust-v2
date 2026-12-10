import type { FolderContents, Places } from "../../folders-api";
import { IconButton } from "../icon-button";
import { Keycap } from "../keycap";
import type { Loadable } from "../loadable";
import { StateLine } from "../state-line";
import { TextButton } from "../text-button";
import { TextField } from "../text-field";
import { CardFoot } from "./card-foot";
import { FolderRow } from "./folder-row";

export type FolderBrowserProps = {
  contents: Loadable<FolderContents>;
  shortcuts: Places["shortcuts"];
  typed: string;
  failure?: string;
  onTypedChange: (typed: string) => void;
  onOpen: (path: string) => void;
  onUse: (contents: FolderContents) => void;
  onBack: () => void;
};

/** A folder picker inside the card, so a path never has to be typed. A typed or pasted one still works. */
export function FolderBrowser({ contents, shortcuts, typed, failure, onTypedChange, onOpen, onUse, onBack }: FolderBrowserProps) {
  const shown = contents.status === "ready" ? contents.data : null;
  const parent = shown?.parent;
  return (
    <>
      <div
        data-feature="first-run-browse"
        className="flex min-h-0 flex-col gap-2"
        onKeyDown={(event) => {
          if (event.key === "Escape") onBack();
        }}
      >
        <div className="flex flex-wrap gap-1">
          {shortcuts.map((shortcut) => (
            <TextButton key={shortcut.path} onClick={() => onOpen(shortcut.path)}>
              {shortcut.name}
            </TextButton>
          ))}
        </div>
        <div className="flex items-center gap-2">
          <IconButton icon="arrow-up" label="Up one folder" disabled={!parent} onClick={() => parent && onOpen(parent.path)} />
          <span className="min-w-0 font-semibold wrap-anywhere">{shown?.folder.shown}</span>
        </div>
        <TextField icon="folder" label="Folder path" value={typed} onChange={onTypedChange} onEnter={() => typed.trim() && onOpen(typed)} />
        <div role="group" aria-label="Folders" className="-m-1 grid min-h-0 content-start overflow-y-auto p-1">
          {contents.status === "loading" && <StateLine kind="loading" />}
          {(contents.status === "error" || contents.status === "unavailable") && <StateLine kind="error" text="Folder not found" />}
          {shown?.folders.length === 0 && <StateLine kind="note" text="No folders here" />}
          {shown?.folders.map((folder, index) => (
            <FolderRow key={folder.path} autoFocus={index === 0} name={folder.name} isRepository={folder.changed_at_ms !== null} onOpen={() => onOpen(folder.path)} />
          ))}
          {shown?.is_truncated && <StateLine kind="note" text="Not all shown" />}
        </div>
      </div>
      {failure && <StateLine kind="error" text={failure} />}
      <CardFoot>
        <TextButton onClick={onBack}>Back</TextButton>
        <span className="flex-1" />
        <Keycap disabled={!shown} onClick={() => shown && onUse(shown)}>
          Use folder
        </Keycap>
      </CardFoot>
    </>
  );
}
