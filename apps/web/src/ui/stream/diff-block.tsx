import { useState } from "react";
import type { DiffRow } from "../../line-diff";
import { joinClasses } from "../join-classes";
import { FoldLine } from "./fold-line";

const ROW_CLASSES = { context: "", add: "bg-added", remove: "bg-removed", skip: "text-muted" } as const;
const ROW_MARKS = { context: " ", add: "+", remove: "-" } as const;
// Rows shown before the one line that opens the rest.
export const DIFF_PREVIEW_ROWS = 40;

type DiffBlockProps = {
  path: string;
  rows: readonly DiffRow[];
  /** Names the diff for assistive technology. Defaults to its file. */
  label?: string;
};

/** An edit as a diff: its file, then its lines on the theme's added and removed tints. A long diff shows its first rows. */
export function DiffBlock({ path, rows, label }: DiffBlockProps) {
  const [isAllShown, setIsAllShown] = useState(false);
  const shown = isAllShown ? rows : rows.slice(0, DIFF_PREVIEW_ROWS);
  const hiddenCount = rows.length - shown.length;
  return (
    <figure aria-label={label ?? `Changes to ${path}`} className="m-0 grid max-w-full grid-cols-1 gap-1">
      {path && <figcaption className="font-mono text-xs leading-relaxed wrap-anywhere text-muted">{path}</figcaption>}
      <pre className="m-0 overflow-auto rounded-control bg-sunk py-2 font-mono text-xs leading-relaxed">
        {shown.map((row, index) => (
          <span key={index} className={joinClasses("block px-3", ROW_CLASSES[row.tone])}>
            {row.tone === "skip" ? `${row.count} unchanged ${row.count === 1 ? "line" : "lines"}` : `${ROW_MARKS[row.tone]} ${row.text}`}
          </span>
        ))}
      </pre>
      {hiddenCount > 0 && <FoldLine label={`${hiddenCount} more lines`} onClick={() => setIsAllShown(true)} />}
    </figure>
  );
}
