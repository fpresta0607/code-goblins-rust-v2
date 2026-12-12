import { lazy, Suspense } from "react";
import { toWords } from "../stream-items";
import { IconButton } from "../ui/icon-button";
import { BarList } from "../ui/stream/bar-list";
import { DiffBlock } from "../ui/stream/diff-block";
import { Drawing } from "../ui/stream/drawing";
import { FlowDiagram } from "../ui/stream/flow-diagram";
import { PlanCard } from "../ui/stream/plan-card";
import { StatGroup } from "../ui/stream/stat-group";
import { TextButton } from "../ui/text-button";
import type { ProducedPart, Widget } from "../visual-schema";
import { diagramFlow } from "./diagram-flow";
import { StreamNote } from "./stream-note";
import { StreamPicture } from "./stream-picture";

const A2uiBody = lazy(() => import("./a2ui-body"));

type ArtifactProps = {
  part: ProducedPart;
  projectId: string | null;
  onOpen?: () => void;
  isWide?: boolean;
  onPickChoice?: (option: string) => void;
};

export function Artifact({ part, projectId, onPickChoice, onOpen, isWide = false }: ArtifactProps) {
  const unreadable = <StreamNote icon="issue" text="Unreadable artifact" />;
  if (part.kind === "invalid") return unreadable;
  if (part.kind === "a2ui") {
    return (
      <Suspense fallback={null}>
        <A2uiBody raw={part.raw} unreadable={unreadable} onOpen={onOpen} />
      </Suspense>
    );
  }
  const { widget } = part;
  const body = renderWidget(widget, projectId, isWide, onPickChoice);
  if (!onOpen || widget.kind === "image" || widget.kind === "choice") return body;
  return (
    <div className="grid min-w-0 grid-cols-1 gap-1">
      <div className="flex items-center justify-between gap-2">
        <span className="text-sm font-semibold wrap-anywhere">{widget.title}</span>
        <IconButton icon="maximize" label={`Open ${widget.title}`} onClick={onOpen} />
      </div>
      <div className="overflow-x-auto">{body}</div>
    </div>
  );
}

function renderWidget(widget: Widget, projectId: string | null, isWide: boolean, onPickChoice?: (option: string) => void) {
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
          isWide={isWide}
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
      return <Drawing label={widget.title} strokes={widget.strokes} />;
  }
}
