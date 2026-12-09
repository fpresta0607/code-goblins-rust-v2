import { StageGraph } from "./stage-graph";
import { StageNode, type MapStage } from "./stage-node";
import { useStageDirection } from "./use-stage-direction";

type StageMapProps = {
  label: string;
  rows: readonly (readonly MapStage[])[];
  openStageId: string | null;
  onSelectStage: (id: string) => void;
};

export function StageMap({ label, rows, openStageId, onSelectStage }: StageMapProps) {
  const { ref, direction } = useStageDirection(rows.length);
  return (
    <div ref={ref} role="group" aria-label={label} data-direction={direction} className="min-w-0 overflow-x-auto p-1">
      <StageGraph
        rows={rows}
        direction={direction}
        renderStage={(stage) => <StageNode stage={stage} direction={direction} isOpen={stage.id === openStageId} onSelect={() => onSelectStage(stage.id)} />}
      />
    </div>
  );
}
