import { Icon } from "../../Icon";
import { Goblin } from "../goblin";
import { Keycap } from "../keycap";
import { Pick } from "../pick";
import { StageGraph } from "../stage-graph";
import { StageRow } from "../stage-row";
import { TextButton } from "../text-button";
import { CardFoot } from "./card-foot";
import { StageRouting, type StageRoutingProps } from "./stage-routing";

export type ProposalStage = {
  id: string;
  persona: string;
  title: string;
  goblinName: string;
  harness: string;
  model: string;
  skillCount: number;
  connectorCount: number;
};

type PlanProposalProps = {
  asker: string;
  playbook: string;
  checkingTier: string;
  stageRows: readonly (readonly ProposalStage[])[];
  selectedStageId: string;
  routing: StageRoutingProps;
  onSelectStage: (id: string) => void;
  onPickPlaybook: () => void;
  onPickCheckingTier: () => void;
  onEdit: () => void;
  onSavePlaybook: () => void;
  onApprove: () => void;
};

export function PlanProposal({
  asker,
  playbook,
  checkingTier,
  stageRows,
  selectedStageId,
  routing,
  onSelectStage,
  onPickPlaybook,
  onPickCheckingTier,
  onEdit,
  onSavePlaybook,
  onApprove,
}: PlanProposalProps) {
  return (
    <div className="grid grid-cols-1 @3xl:grid-route @3xl:h-full @3xl:min-h-0">
      <div className="grid min-h-0 grid-cols-1 content-start justify-items-start gap-2 overflow-auto px-3 pt-2 pb-6 @3xl:px-6">
        <div className="flex items-center gap-2">
          <Goblin persona="ceo" state="idle" size="sm" />
          <span className="font-semibold">{asker}</span>
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <Pick lead={<Icon name="list" />} label="Playbook" value={playbook} note="playbook" onClick={onPickPlaybook} />
          <Pick lead={<Icon name="shield" />} label="Checking tier" value={checkingTier} note="checking" onClick={onPickCheckingTier} />
        </div>
        <StageGraph
          rows={stageRows}
          direction="down"
          renderStage={(stage) => <StageRow {...stage} isOpen={stage.id === selectedStageId} onSelect={() => onSelectStage(stage.id)} />}
        />
        <div className="w-full">
          <CardFoot>
            <TextButton onClick={onEdit}>Edit</TextButton>
            <TextButton onClick={onSavePlaybook}>Save playbook</TextButton>
            <span className="flex-1" />
            <Keycap icon="check" onClick={onApprove}>
              Approve
            </Keycap>
          </CardFoot>
        </div>
      </div>
      <StageRouting {...routing} />
    </div>
  );
}
