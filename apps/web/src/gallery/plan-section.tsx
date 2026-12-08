import { PlaybookRow } from "../ui/playbook-row";
import { RadarChart } from "../ui/radar-chart";
import { StageRow } from "../ui/stage-row";
import { noop } from "./fixtures";
import { GalleryGroup } from "./gallery-group";
import { GallerySection } from "./gallery-section";
import { PlanReviewStates } from "./plan-review-states";

const AXES = ["coding", "reasoning", "speed", "cost", "context", "tools"];

export function PlanSection() {
  return (
    <GallerySection id="plans" title="Plans and playbooks">
      <GalleryGroup title="Stages">
        <div className="grid max-w-composer gap-2">
          <StageRow persona="researcher" title="Research" goblinName="Wren" harness="gemini" model="Gemini 3 Pro" skillCount={0} connectorCount={2} onSelect={noop} />
          <StageRow persona="designer" title="Design" goblinName="Iris" harness="claude" model="Opus 5.5 high" skillCount={2} connectorCount={1} isOpen onSelect={noop} />
          <StageRow persona="builder" title="Build" goblinName="Pip" harness="codex" model="GPT-5.5 Codex" skillCount={1} connectorCount={0} onSelect={noop} />
          <div className="grid grid-cols-2 gap-2">
            <StageRow persona="reviewer" title="Review" goblinName="Moss" harness="claude" model="Sonnet 5.5" skillCount={0} connectorCount={0} onSelect={noop} />
            <StageRow persona="tester" title="Test" goblinName="Fig" harness="pi" model="Pi" skillCount={0} connectorCount={1} onSelect={noop} />
          </div>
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
    </GallerySection>
  );
}
