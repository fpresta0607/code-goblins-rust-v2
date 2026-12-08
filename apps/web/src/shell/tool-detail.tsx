import { useState } from "react";
import type { ToolDetail } from "../stream-items";
import { DiffBlock } from "../ui/stream/diff-block";
import { ShellBlock } from "../ui/stream/shell-block";
import { StreamNote } from "./stream-note";

// Lines of output shown before the one line that opens the rest.
const OUTPUT_PREVIEW_LINES = 12;

/** What a tool row opens to: the command and its output, the edit as a diff, then whatever else the call reported. */
export function ToolDetailView({ detail }: { detail: ToolDetail }) {
  const [isAllShown, setIsAllShown] = useState(false);
  const output = detail.content.flatMap((item) => (item.kind === "text" ? item.text.replace(/\n$/, "").split("\n") : []));
  const shown = isAllShown ? output : output.slice(0, OUTPUT_PREVIEW_LINES);
  return (
    <>
      {(output.length > 0 || detail.command !== undefined) && (
        <ShellBlock command={detail.command} lines={shown.map((text) => ({ text }))} hiddenLineCount={output.length - shown.length} onShowRest={() => setIsAllShown(true)} />
      )}
      {detail.content.map((item, index) => {
        if (item.kind === "diff") return <DiffBlock key={index} path={item.path} rows={item.rows} />;
        // The journal names a terminal and holds none of what it printed.
        if (item.kind === "terminal") return <StreamNote key={index} icon="terminal" text="Terminal output not recorded" />;
        if (item.kind === "attachment") return <StreamNote key={index} icon={item.attachment.icon} text={item.attachment.label} detail={item.attachment.detail || undefined} />;
        return null;
      })}
      {detail.locations.length > 1 && (
        <ul className="grid font-mono text-xs leading-relaxed text-muted">
          {detail.locations.map((location, index) => (
            <li key={index} className="wrap-anywhere">
              {location.line === undefined ? location.path : `${location.path}:${location.line}`}
            </li>
          ))}
        </ul>
      )}
      {detail.isTruncated && <StreamNote icon="issue" text="Shortened to fit the journal" />}
    </>
  );
}
