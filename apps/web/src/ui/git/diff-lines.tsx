import { Fragment, useState } from "react";
import { Icon } from "../../Icon";
import { IconButton } from "../icon-button";
import { joinClasses } from "../join-classes";
import { FoldLine } from "../stream/fold-line";
import type { DiffLine, NoteView } from "./git-types";

const ROW_TONES = { context: "", add: "bg-added", remove: "bg-removed" } as const;
const MARKS = { context: " ", add: "+", remove: "-" } as const;
const NUMBER_CLASSES = "min-w-control-lg flex-none px-2 text-right text-muted";
export const DIFF_PAGE_LINES = 400;

export type NoteControls = {
  byLine: ReadonlyMap<number, readonly NoteView[]>;
  openLine: number | null;
  draft: string;
  isBusy: boolean;
  onOpen: (line: number) => void;
  onDraftChange: (draft: string) => void;
  onSend: () => void;
};

type DiffLinesProps = { label: string; lines: readonly DiffLine[]; notes?: NoteControls };

export function DiffLines({ label, lines, notes }: DiffLinesProps) {
  const [isAllShown, setIsAllShown] = useState(false);
  const shown = isAllShown ? lines : lines.slice(0, DIFF_PAGE_LINES);
  return (
    <div className="grid gap-1">
      <div role="group" aria-label={label} className="overflow-x-auto rounded-control bg-sunk py-2 font-mono text-xs leading-relaxed">
        {shown.map((line, index) => {
          if (line.tone === "skip") {
            return <p key={index} className="sticky left-0 px-3 text-muted">{`${line.count} unchanged ${line.count === 1 ? "line" : "lines"}`}</p>;
          }
          const lineNumber = line.newLine;
          return (
            <Fragment key={index}>
              <div className={joinClasses("flex", ROW_TONES[line.tone])}>
                {notes && lineNumber !== null ? (
                  <button
                    type="button"
                    aria-label={`Add a note on line ${lineNumber}`}
                    title={`Add a note on line ${lineNumber}`}
                    onClick={() => notes.onOpen(lineNumber)}
                    className={joinClasses(NUMBER_CLASSES, "rounded-control hover:bg-tint hover:text-text")}
                  >
                    {lineNumber}
                  </button>
                ) : (
                  <span aria-hidden="true" className={NUMBER_CLASSES}>
                    {lineNumber ?? line.oldLine}
                  </span>
                )}
                <span aria-hidden="true" className="w-4 flex-none text-center text-muted">
                  {MARKS[line.tone]}
                </span>
                <span className="min-w-0 flex-1 pr-3 whitespace-pre">{line.text}</span>
              </div>
              {notes &&
                lineNumber !== null &&
                notes.byLine.get(lineNumber)?.map((note) => (
                  <p key={note.id} className="sticky left-0 flex items-start gap-2 px-3 py-1 font-body text-sm">
                    <Icon name="comment" className="mt-1 flex-none text-muted" />
                    <span className="wrap-anywhere">{note.text}</span>
                  </p>
                ))}
              {notes && lineNumber !== null && notes.openLine === lineNumber && (
                <div className="sticky left-0 flex items-center gap-2 px-3 py-1 font-body text-sm">
                  <div className="field-frame flex h-control-md min-w-0 flex-1 items-center rounded-control bg-canvas px-2">
                    <input
                      aria-label={`Note on line ${lineNumber}`}
                      placeholder="Add a note"
                      value={notes.draft}
                      autoFocus
                      onChange={(event) => notes.onDraftChange(event.target.value)}
                      onKeyDown={(event) => {
                        if (event.key === "Enter" && notes.draft.trim() && !notes.isBusy) notes.onSend();
                      }}
                      className="min-w-0 flex-1 text-text placeholder:text-muted"
                    />
                  </div>
                  <IconButton icon="send" label="Send note" disabled={notes.isBusy || !notes.draft.trim()} onClick={notes.onSend} />
                </div>
              )}
            </Fragment>
          );
        })}
      </div>
      {lines.length > shown.length && <FoldLine label={`${lines.length - shown.length} more lines`} onClick={() => setIsAllShown(true)} />}
    </div>
  );
}
