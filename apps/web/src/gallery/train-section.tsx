import { LandingCard } from "../ui/cards/landing-card";
import { noop } from "./fixtures";
import { GallerySection } from "./gallery-section";
import { StateGrid } from "./state-grid";
import { EVERY_STATE_GROUPS, HELD_GROUPS, IDLE_REMOVAL, LANDING_CARDS, OUT_OF_DATE_CARD, OUT_OF_DATE_GROUPS, PINNED_GROUPS, REFUSED, REMOVABLE_CARD, REMOVING, UNREADABLE_GROUPS } from "./train-fixtures";
import { TrainState } from "./train-state";

export function TrainSection() {
  return (
    <GallerySection id="merge-train" title="Merge train">
      <StateGrid title="Merge train states">
        <TrainState detail="engine reply" groups={PINNED_GROUPS} removal={IDLE_REMOVAL} />
        <TrainState detail="every state" groups={EVERY_STATE_GROUPS} removal={IDLE_REMOVAL} />
        <TrainState detail="held, no entries" groups={HELD_GROUPS} removal={IDLE_REMOVAL} />
        <TrainState detail="removing" groups={PINNED_GROUPS} removal={REMOVING} />
        <TrainState detail="removal refused" groups={PINNED_GROUPS} removal={REFUSED} />
        <TrainState detail="unreadable" groups={UNREADABLE_GROUPS} removal={IDLE_REMOVAL} />
        <TrainState detail="out of date" groups={OUT_OF_DATE_GROUPS} removal={IDLE_REMOVAL} />
      </StateGrid>
      <StateGrid title="Landings that need you">
        {LANDING_CARDS.map((view, index) => (
          <LandingCard
            key={view.entryId}
            view={view}
            pager={{ position: index, total: LANDING_CARDS.length, onPositionChange: noop }}
            isRemoving={false}
            failure={null}
            onOpenQuest={noop}
            onRemove={noop}
          />
        ))}
      </StateGrid>
      <StateGrid title="A landing card removing, refused, and out of date">
        {[
          { detail: "removing", view: REMOVABLE_CARD, isRemoving: true, failure: null },
          { detail: "refused", view: REMOVABLE_CARD, isRemoving: false, failure: REFUSED.failure?.message ?? null },
          { detail: "out of date", view: OUT_OF_DATE_CARD, isRemoving: false, failure: null },
        ].map(({ detail, view, isRemoving, failure }) => (
          <div key={detail} role="group" aria-label={`Landing card: ${detail}`}>
            <LandingCard view={view} isRemoving={isRemoving} failure={failure} onOpenQuest={noop} onRemove={noop} />
          </div>
        ))}
      </StateGrid>
    </GallerySection>
  );
}
