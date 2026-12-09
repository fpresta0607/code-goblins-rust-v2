import { PlaybookRow } from "../ui/playbook-row";
import { RadarChart } from "../ui/radar-chart";
import { StageGraph } from "../ui/stage-graph";
import { StageRow } from "../ui/stage-row";
import { PROPOSAL_STAGE_ROWS } from "./card-fixtures";
import { noop } from "./fixtures";
import { GalleryGroup } from "./gallery-group";
import { GallerySection } from "./gallery-section";
import { PlanEditorStates } from "./plan-editor-fixture";
import { PlanReviewStates } from "./plan-review-states";
import { StateGrid } from "./state-grid";

const AXES = ["coding", "reasoning", "speed", "cost", "context", "tools"];

export function PlanSection() {
  return (
    <GallerySection id="plans" title="Plans and playbooks">
      <GalleryGroup title="Stages">
        <div className="max-w-composer">
          <StageGraph rows={PROPOSAL_STAGE_ROWS} direction="down" renderStage={(stage) => <StageRow {...stage} isOpen={stage.id === "design"} onSelect={noop} />} />
        </div>
      </GalleryGroup>

      <GalleryGroup title="Radar">
        <div className="w-composer max-w-full">
          <RadarChart
            label="What the Design stage needs against Opus 5.5 high"
            axes={AXES}
            need={[0.55, 0.8, 0.5, 0.4, 0.4, 0.8]}
            fit={[0.9, 0.5, 0.5, 0.4, 0.5, 0.8]}
          />
        </div>
      </GalleryGroup>

      <GalleryGroup title="Playbooks">
        <div className="grid w-sidebar gap-1 rounded-surface bg-sunk p-3">
          <PlaybookRow name="Design work" detail="Mobbin, shadcn" personas={["researcher", "designer", "builder", "reviewer"]} isOpen onSelect={noop} />
          <PlaybookRow name="Bug fix" detail="failing test first" personas={["debugger", "builder", "reviewer"]} onSelect={noop} />
          <PlaybookRow name="Security review" detail="read only" personas={["security", "reviewer"]} onSelect={noop} />
        </div>
      </GalleryGroup>

      <PlanReviewStates />

      <StateGrid title="Plan editor: as proposed, and a stage added and refused">
        <PlanEditorStates />
      </StateGrid>
    </GallerySection>
  );
}
