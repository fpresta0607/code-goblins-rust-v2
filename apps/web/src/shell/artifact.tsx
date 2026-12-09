import { toWords } from "../stream-items";
import { FlowDiagram } from "../ui/stream/flow-diagram";
import { BarList } from "../ui/stream/bar-list";
import { DiffBlock } from "../ui/stream/diff-block";
import { PlanCard } from "../ui/stream/plan-card";
import { StatGroup } from "../ui/stream/stat-group";
import { TextButton } from "../ui/text-button";
import type { Widget } from "../visual-schema";
import { diagramFlow } from "./diagram-flow";
import { StreamNote } from "./stream-note";
import { StreamPicture } from "./stream-picture";

type ArtifactProps = {
  widget: Widget;
  projectId: string | null;
  onPickChoice?: (option: string) => void;
};

/** Numbers, charts, tables and edits a goblin produced, drawn from the theme's tokens. */
export function Artifact({ widget, projectId, onPickChoice }: ArtifactProps) {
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
      if (projectId === null) return <StreamNote icon="image" text={`${toWords(widget.kind)}: ${widget.title}`} />;
      return <StreamPicture widget={widget} projectId={projectId} />;
    case "diagram": {
      const flow = diagramFlow(widget);
      const links = widget.edges.map((edge) => `${widget.nodes.find((node) => node.id === edge.from)?.label} to ${widget.nodes.find((node) => node.id === edge.to)?.label}`);
      return <FlowDiagram label={[widget.title, ...links].join(", ")} nodes={flow.nodes} links={flow.links} />;
    }
    case "drawing":
      return <StreamNote icon="image" text={`${toWords(widget.kind)}: ${widget.title}`} />;
  }
}
