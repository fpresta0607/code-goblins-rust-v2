import { Fragment, useEffect, useMemo, useRef, useState } from "react";
import { diffRows, wholeFileLines, type DiffRow } from "../../shell/git-model";
import { PREFERENCES } from "../../shell/preferences";
import { Icon } from "../../Icon";
import { IconButton } from "../icon-button";
import { joinClasses } from "../join-classes";
import { ready } from "../loadable";
import { Loaded } from "../loaded";
import { StateLine } from "../state-line";
import { useLoadable } from "../use-loadable";
import { FoldLine } from "../stream/fold-line";
import type { DiffLine, LineRange, NoteView, ReviewFile } from "./git-types";

const ROW_TONES = { context: "", add: "bg-added", remove: "bg-removed" } as const;
const MARKS = { context: " ", add: "+", remove: "-" } as const;
const NUMBER_CLASSES = "min-w-control-lg flex-none px-2 text-right text-muted";
export const DIFF_PAGE_LINES = 400;

export type NoteControls = {
  byLine: ReadonlyMap<number, readonly NoteView[]>;
  selection: LineRange | null;
  draft: string;
  isBusy: boolean;
  onOpen: (range: LineRange) => void;
  onDraftChange: (draft: string) => void;
  onCancel: () => void;
  onSend: () => void;
};

const VIEWS = ["Unified", "Split", "Whole file"] as const;
const VIEW_KEY = "goblins.git.diff-view";
const MAX_NOTE_LINES = 200;
type View = (typeof VIEWS)[number];
type DiffLinesProps = { label: string; path: string; lines: readonly DiffLine[]; notes?: NoteControls; readFile?: ReviewFile };

export function DiffLines({ label, path, lines, notes, readFile }: DiffLinesProps) {
  const [view, setView] = useState<View>(() => {
    const saved = PREFERENCES.getItem(VIEW_KEY);
    return VIEWS.find((item) => item === saved) ?? "Unified";
  });
  const [isAllShown, setIsAllShown] = useState(false);
  const isDeleted = !lines.some((line) => line.tone !== "skip" && line.newLine !== null);
  const active = view === "Whole file" && isDeleted ? "Unified" : view;
  const isSplit = active === "Split";
  const container = useRef<HTMLDivElement>(null);
  const [shownPath, setShownPath] = useState<string | null>(null);
  const isWhole = active === "Whole file" && readFile !== undefined;
  useEffect(() => {
    if (!isWhole || shownPath === path || !container.current) return;
    const observer = new IntersectionObserver(([entry]) => {
      if (entry.isIntersecting) setShownPath(path);
    });
    observer.observe(container.current);
    return () => observer.disconnect();
  }, [isWhole, path, shownPath]);
  const isReading = isWhole && shownPath === path;
  const file = useLoadable(isReading ? async (signal) => wholeFileLines(await readFile(path, signal), lines) : null, `${active}:${path}`);
  const isLoading = isReading && file.state.status === "loading";
  const state = isReading && !isLoading ? file.state : ready(lines);
  const content = state.status === "ready" ? state.data : [];
  const rows = useMemo(() => diffRows(content, isSplit), [content, isSplit]);
  const shown = isAllShown ? rows : rows.slice(0, DIFF_PAGE_LINES);
  const selection = notes?.selection;
  const start = selection?.line;
  const end = selection?.end_line ?? start;
  const location = start === end ? `line ${start}` : `lines ${start}-${end}`;
  const cell = (line: DiffRow["after"], isBefore: boolean) => {
    if (!line) return <div />;
    const number = isBefore ? line.oldLine : line.newLine;
    const isSelected = number !== null && start !== undefined && end !== undefined && number >= start && number <= end;
    const canExtend = start !== undefined && number !== null && number !== start && !selection?.end_line;
    const action = canExtend ? `End note on line ${number}` : `Add a note on line ${number}`;
    return (
      <div className={joinClasses("flex min-w-0 items-start", ROW_TONES[line.tone], isBefore && "border-r border-divider")}>
        {notes && !isBefore && number !== null ? (
          <button
            type="button"
            aria-label={action}
            title={action}
            aria-pressed={isSelected}
            disabled={notes.isBusy || (canExtend && Math.abs(number - start) >= MAX_NOTE_LINES)}
            onClick={() => notes.onOpen(canExtend ? { line: Math.min(start, number), end_line: Math.max(start, number) } : { line: number })}
            className={joinClasses(NUMBER_CLASSES, "flex items-start justify-end self-stretch hover:bg-tint hover:text-text aria-pressed:bg-tint aria-pressed:text-action disabled:opacity-50")}
          >
            {number}
          </button>
        ) : (
          <span aria-hidden="true" className={NUMBER_CLASSES}>{number ?? line.oldLine}</span>
        )}
        <span aria-hidden="true" className="w-4 flex-none text-center text-muted">{MARKS[line.tone]}</span>
        <span className="min-w-0 flex-1 pr-2 whitespace-pre-wrap wrap-anywhere">{line.text}</span>
      </div>
    );
  };

  return (
    <div ref={container} className="grid min-w-0 gap-1">
      <div role="group" aria-label="Diff view" className="flex flex-wrap gap-1 text-xs">
        {VIEWS.map((item) => (
          <button
            type="button"
            key={item}
            disabled={item === "Whole file" && isDeleted}
            aria-pressed={item === active}
            className="h-control-md rounded-control px-2 font-medium text-muted hover:bg-tint aria-pressed:bg-tint aria-pressed:text-text disabled:opacity-50"
            onClick={() => {
              setView(item);
              PREFERENCES.setItem(VIEW_KEY, item);
            }}
          >
            {item}
          </button>
        ))}
      </div>
      {isLoading && <StateLine kind="loading" text="Loading whole file" />}
      <Loaded state={state} unavailable="Whole file unavailable" onRetry={file.reload}>
        {() => (
          <div role="group" aria-label={label} className="min-w-0 rounded-control bg-sunk py-2 font-mono text-xs leading-relaxed">
            {isSplit && (
              <div className="grid grid-cols-2 pb-1 font-body text-muted">
                <span className="px-3">Before</span><span className="px-3">After</span>
              </div>
            )}
            {shown.map(({ before, after, skipped }, index) => {
              if (skipped !== undefined) {
                return <p key={index} className="px-3 text-muted">{`${skipped} unchanged ${skipped === 1 ? "line" : "lines"}`}</p>;
              }
              const lineNumber = after?.newLine ?? null;
              return (
                <Fragment key={index}>
                  {isSplit ? <div className="grid grid-cols-2">{cell(before, true)}{cell(after, false)}</div> : cell(after, false)}
                  {notes &&
                    lineNumber !== null &&
                    notes.byLine.get(lineNumber)?.map((note) => (
                      <p key={note.id} className="sticky left-0 flex items-start gap-2 px-3 py-1 font-body text-sm">
                        <Icon name="comment" className="mt-1 flex-none text-muted" />
                        {note.end_line && <span className="flex-none font-mono text-xs text-muted">{lineNumber}-{note.end_line}</span>}
                        <span className="wrap-anywhere">{note.text}</span>
                      </p>
                    ))}
                  {notes && lineNumber !== null && start === lineNumber && (
                    <div className="sticky left-0 flex items-center gap-2 px-3 py-1 font-body text-sm">
                      <span className="flex-none font-mono text-xs text-muted">{start === end ? start : `${start}-${end}`}</span>
                      <div className="field-frame flex h-control-md min-w-0 flex-1 items-center rounded-control bg-canvas px-2">
                        <input
                          aria-label={`Note on ${location}`}
                          placeholder="Add a note"
                          value={notes.draft}
                          autoFocus
                          onChange={(event) => notes.onDraftChange(event.target.value)}
                          onKeyDown={(event) => {
                            if (event.key === "Escape" && !notes.isBusy) {
                              event.stopPropagation();
                              notes.onCancel();
                            }
                            if (event.key === "Enter" && notes.draft.trim() && !notes.isBusy) notes.onSend();
                          }}
                          className="min-w-0 flex-1 text-text placeholder:text-muted"
                        />
                      </div>
                      <IconButton icon="close" label="Cancel note" disabled={notes.isBusy} onClick={notes.onCancel} />
                      <IconButton icon="send" label="Send note" disabled={notes.isBusy || !notes.draft.trim()} onClick={notes.onSend} />
                    </div>
                  )}
                </Fragment>
              );
            })}
          </div>
        )}
      </Loaded>
      {rows.length > shown.length && <FoldLine label={`${rows.length - shown.length} more lines`} onClick={() => setIsAllShown(true)} />}
    </div>
  );
}
