import { StageGraph } from "./stage-graph";
import { StageNode, type MapStage } from "./stage-node";

type StageMapProps = {
  label: string;
  rows: readonly (readonly MapStage[])[];
  openStageId: string | null;
  onSelectStage: (id: string) => void;
};

export function StageMap({ label, rows, openStageId, onSelectStage }: StageMapProps) {
  return (
    <div role="group" aria-label={label} className="grid gap-2">
      <StageGraph rows={rows} renderStage={(stage) => <StageNode stage={stage} isOpen={stage.id === openStageId} onSelect={() => onSelectStage(stage.id)} />} />
    </div>
  );
}
