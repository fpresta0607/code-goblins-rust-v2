import { ModelChangeCard } from "../ui/cards/model-change-card";
import { cardChanges } from "../ui/decision-model-rules";
import { DECISION_MODEL, PROPOSAL } from "./decision-model-fixtures";
import { noop } from "./fixtures";
import { GalleryGroup } from "./gallery-group";

export function ModelChangeStates() {
  const stopping = { ...PROPOSAL, text: "The CEO proposes that the decision model send no project's briefs.", changes: { project_ids: [] } };
  return (
    <GalleryGroup title="Decision model proposal">
      <div className="grid grid-cols-1 items-start gap-6 lg:grid-cols-2 rounded-surface p-2 ring-1 ring-divider sm:p-6">
        <ModelChangeCard age="4m" text={PROPOSAL.text} changes={cardChanges(PROPOSAL, DECISION_MODEL)} onDecline={noop} onApply={noop} />
        <ModelChangeCard age="2h" text={stopping.text} changes={cardChanges(stopping, DECISION_MODEL)} pager={{ position: 1, total: 2, onPositionChange: noop }} isBusy onDecline={noop} onApply={noop} />
      </div>
    </GalleryGroup>
  );
}
