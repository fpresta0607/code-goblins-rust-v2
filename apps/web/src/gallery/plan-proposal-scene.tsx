import { useState } from "react";
import { Icon } from "../Icon";
import { PlanProposal } from "../ui/cards/plan-proposal";
import { Tile } from "../ui/tile";
import { Wall } from "../ui/wall";
import { AppWindow } from "./app-window";
import { PROPOSAL_STAGE_ROWS, ROUTING_AXES, STAGE_ROUTING } from "./card-fixtures";
import { CommandCenterKeycap } from "./command-center-keycap";
import { CrewSidebar } from "./crew-sidebar";
import { noop } from "./fixtures";
import { WorkChat } from "./work-chat";

const STAGES = PROPOSAL_STAGE_ROWS.flat();

export function PlanProposalScene() {
  const [selectedStageId, setSelectedStageId] = useState("design");
  const [draft, setDraft] = useState("");
  const stage = STAGES.find((candidate) => candidate.id === selectedStageId) ?? STAGES[0];
  const routing = STAGE_ROUTING[stage.id];
  return (
    <AppWindow title="The CEO proposes a graph" isCollapsed>
      <div className="hidden lg:contents">
        <CrewSidebar isCollapsed openIds={["ceo"]} commandCenterCount={1} />
      </div>
      <div className="relative isolate grid min-h-0 min-w-0 grid-cols-1 lg:grid-work-tiled">
        <Wall scene="working" isVeiled />
        <div className="hidden min-h-0 min-w-0 lg:grid">
          <WorkChat
            prompt="Redesign the checkout page."
            reply="This is design work, so I picked the Design work playbook: five stages, with Iris on the design itself."
          >
            <CommandCenterKeycap />
          </WorkChat>
        </div>
        <div className="@container grid min-h-0 min-w-0 lg:border-l lg:border-divider">
          <Tile lead={<Icon name="inbox" />} name="Command Center" detail="plan" onNewTile={noop} onClose={noop}>
            <PlanProposal
              asker="The CEO proposes Checkout redesign"
              playbook="Design work"
              checkingTier="Deep"
              stageRows={PROPOSAL_STAGE_ROWS}
              selectedStageId={stage.id}
              routing={{
                persona: stage.persona,
                title: stage.title,
                goblinName: stage.goblinName,
                radar: { label: `What the ${stage.title} stage needs against ${stage.model}`, axes: ROUTING_AXES, need: routing.need, fit: routing.fit },
                modelName: stage.model,
                facts: routing.facts,
                draft,
                onDraftChange: setDraft,
                onAddNote: () => setDraft(""),
                onDictate: noop,
              }}
              onSelectStage={setSelectedStageId}
              onPickPlaybook={noop}
              onPickCheckingTier={noop}
              onEdit={noop}
              onSavePlaybook={noop}
              onApprove={noop}
            />
          </Tile>
        </div>
      </div>
    </AppWindow>
  );
}
