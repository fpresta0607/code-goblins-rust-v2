import type { CSSProperties, ReactNode } from "react";
import { joinClasses } from "./join-classes";
import { graphLayout, type GraphStage } from "./stage-graph-layout";

export type StageDirection = "across" | "down";

type Piece = "nodeBefore" | "nodeAfter" | "gapBefore" | "gapAfter" | "gapUp" | "gapDown";

const PIECE_CLASSES: Readonly<Record<StageDirection, Readonly<Record<Piece, string | null>>>> = {
  across: {
    nodeBefore: "stage-across-node-before",
    nodeAfter: "stage-across-node-after",
    gapBefore: "stage-across-gap-before",
    gapAfter: "stage-across-gap-after",
    gapUp: "stage-across-gap-up",
    gapDown: "stage-across-gap-down",
  },
  down: {
    nodeBefore: null,
    nodeAfter: "stage-down-node-after",
    gapBefore: "stage-down-gap-before",
    gapAfter: "stage-down-gap-after",
    gapUp: "stage-down-gap-up",
    gapDown: "stage-down-gap-down",
  },
};

const NODE_CELL_CLASSES: Readonly<Record<StageDirection, string>> = { across: "relative flex justify-center pb-4", down: "relative pt-1 pb-2" };

type StageGraphProps<Stage extends GraphStage> = {
  rows: readonly (readonly Stage[])[];
  direction: StageDirection;
  renderStage: (stage: Stage) => ReactNode;
};

function track(count: number, item: string): string {
  return Array.from({ length: count }, () => item).join(" var(--stage-gap) ");
}

export function StageGraph<Stage extends GraphStage>({ rows, direction, renderStage }: StageGraphProps<Stage>) {
  const layout = graphLayout(rows);
  const pieces = PIECE_CLASSES[direction];
  const isAcross = direction === "across";
  const line = (piece: Piece, reached: boolean | null) => {
    const pieceClass = pieces[piece];
    return reached === null || pieceClass === null ? null : <i aria-hidden="true" data-reached={reached} className={joinClasses("stage-line", pieceClass)} />;
  };
  const place = (flow: number, lane: number, isSpanning: boolean): CSSProperties =>
    isAcross ? { gridColumn: flow + 1, gridRow: lane + 1 } : { gridRow: flow + 1, gridColumn: isSpanning ? "1 / -1" : lane + 1 };
  const template: CSSProperties = isAcross
    ? { gridTemplateColumns: track(layout.ranks, "var(--stage-column)") }
    : { gridTemplateColumns: `repeat(${layout.lanes}, minmax(0, 1fr))`, gridTemplateRows: track(layout.ranks, "auto") };

  return (
    <div className={joinClasses("grid", isAcross ? "w-max" : "w-full")} style={template}>
      {layout.nodes.map((node) => (
        <div key={node.stage.id} className={NODE_CELL_CLASSES[direction]} style={place(node.rank * 2, node.lane, node.isAlone)}>
          {line("nodeBefore", node.before)}
          {line("nodeAfter", node.after)}
          {renderStage(node.stage)}
        </div>
      ))}
      {layout.gaps.map((gap) => (
        <div key={`gap:${gap.gap}:${gap.lane}`} className="relative" style={place(gap.gap * 2 + 1, gap.lane, false)}>
          {line("gapBefore", gap.before)}
          {line("gapAfter", gap.after)}
          {line("gapUp", gap.up)}
          {line("gapDown", gap.down)}
        </div>
      ))}
    </div>
  );
}
