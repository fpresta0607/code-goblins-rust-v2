import { Icon } from "../Icon";
import { toWords } from "../stream-items";
import { actionRowClasses } from "../ui/stream/action-row";
import { BarList } from "../ui/stream/bar-list";
import { DiffBlock } from "../ui/stream/diff-block";
import { PlanCard } from "../ui/stream/plan-card";
import { StatGroup } from "../ui/stream/stat-group";
import { TextButton } from "../ui/text-button";
import type { Widget } from "../visual-schema";
import { StreamNote } from "./stream-note";

type ArtifactProps = {
  widget: Widget;
  onPickChoice?: (option: string) => void;
  onOpenFile?: (path: string) => void;
};

/** Numbers, charts, tables and edits a goblin produced, drawn from the theme's tokens. */
export function Artifact({ widget, onPickChoice, onOpenFile }: ArtifactProps) {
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
      return <DiffBlock label={widget.title} path={widget.path} rows={widget.lines} />;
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
    case "image":
      if (!onOpenFile) return <StreamNote icon="image" text={`${toWords(widget.kind)}: ${widget.title}`} />;
      return (
        <button type="button" data-feature="stream-picture" aria-label={`Open ${widget.title}`} onClick={() => onOpenFile(widget.path)} className={actionRowClasses(false)}>
          <Icon name="image" className="text-muted" />
          <span className="font-semibold">{widget.title}</span>
          <span className="min-w-0 font-mono text-xs leading-relaxed wrap-anywhere text-muted">{widget.path}</span>
        </button>
      );
    case "diagram":
    case "drawing":
      return <StreamNote icon="image" text={`${toWords(widget.kind)}: ${widget.title}`} />;
  }
}
