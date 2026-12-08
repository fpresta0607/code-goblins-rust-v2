import { GallerySection } from "./gallery-section";
import { STAGE_MAPS } from "./stage-map-fixtures";
import { StageMapState } from "./stage-map-state";
import { StateGrid } from "./state-grid";

export function QuestsSection() {
  return (
    <GallerySection id="quests" title="Quests">
      <StateGrid title="Stage map">
        {STAGE_MAPS.map((fixture) => (
          <StageMapState key={fixture.detail} fixture={fixture} />
        ))}
      </StateGrid>
    </GallerySection>
  );
}
