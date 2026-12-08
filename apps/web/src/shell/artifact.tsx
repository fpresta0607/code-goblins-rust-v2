import { toWords } from "../stream-items";
import { joinClasses } from "../ui/join-classes";
import { BarList } from "../ui/stream/bar-list";
import { PlanCard } from "../ui/stream/plan-card";
import { StatGroup } from "../ui/stream/stat-group";
import { TextButton } from "../ui/text-button";
import type { Widget } from "../visual-schema";
import { StreamNote } from "./stream-note";

const DIFF_LINE_CLASSES = { context: "", add: "bg-added", remove: "bg-removed" } as const;
const DIFF_MARKS = { context: " ", add: "+", remove: "-" } as const;

type ArtifactProps = {
  widget: Widget;
  onPickChoice?: (option: string) => void;
};

/** Numbers, charts, tables and edits a goblin produced, drawn from the theme's tokens. */
export function Artifact({ widget, onPickChoice }: ArtifactProps) {
  switch (widget.kind) {
    case "metrics":
      return (
        <div role="group" aria-label={widget.title}>
          <StatGroup stats={widget.items.map((item) => ({ value: item.value, label: item.label }))} />
        </div>
      );
    case "bar":
    case "line": {
      const peak = Math.max(...widget.items.map((item) => Math.abs(item.value)), 0);
      return (
        <BarList
          label={`${widget.title}, ${widget.unit}`}
          bars={widget.items.map((item) => ({
            label: item.label,
            value: `${item.value.toLocaleString()} ${widget.unit}`,
            ratio: peak > 0 ? Math.abs(item.value) / peak : 0,
          }))}
        />
      );
    }
    case "checklist":
      return <PlanCard title={widget.title} steps={widget.items.map((item) => ({ label: item.label, status: item.done ? "done" : "pending" }))} />;
    case "table":
      return (
        <table aria-label={widget.title} className="w-full max-w-measure text-left text-sm">
          <thead>
            <tr>
              {widget.columns.map((column) => (
                <th key={column} scope="col" className="pr-4 pb-1 text-xs font-normal text-muted">
                  {column}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {widget.rows.map((row, rowIndex) => (
              <tr key={rowIndex} className="border-t border-divider">
                {row.map((cell, cellIndex) => (
                  <td key={cellIndex} className="py-1 pr-4 align-top">
                    {cell}
                  </td>
                ))}
              </tr>
            ))}
          </tbody>
        </table>
      );
    case "diff":
      return (
        <figure aria-label={widget.title} className="m-0 grid max-w-full grid-cols-1 gap-1">
          <figcaption className="font-mono text-xs leading-relaxed text-muted">{widget.path}</figcaption>
          <pre className="m-0 overflow-auto rounded-control bg-sunk py-2 font-mono text-xs leading-relaxed">
            {widget.lines.map((line, index) => (
              <span key={index} className={joinClasses("block px-3", DIFF_LINE_CLASSES[line.tone])}>
                {`${DIFF_MARKS[line.tone]} ${line.text}`}
              </span>
            ))}
          </pre>
        </figure>
      );
    case "choice":
      return (
        <div role="group" aria-label={widget.title} className="flex flex-wrap gap-1">
          {widget.options.map((option) => (
            <TextButton key={option} disabled={!onPickChoice} onClick={() => onPickChoice?.(option)}>
              {option}
            </TextButton>
          ))}
        </div>
      );
    case "diagram":
    case "drawing":
    case "image":
      return <StreamNote icon="image" text={`${toWords(widget.kind)}: ${widget.title}`} />;
  }
}
