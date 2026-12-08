import { GallerySection } from "./gallery-section";
import { RULES } from "./quest-fixtures";
import { ERROR_DETAIL, LIVE_TODAY_DETAIL, LOADING_DETAIL, LOGIN_DETAIL, NO_STAGES_DETAIL, QUEST_ROWS } from "./quest-panel-fixtures";
import { QuestsState } from "./quests-state";
import { STAGE_MAPS } from "./stage-map-fixtures";
import { StageMapState } from "./stage-map-state";
import { StateGrid } from "./state-grid";

const RULES_READY = { status: "ready", data: [{ projectName: "atlas", rules: RULES }] } as const;
const NO_RULES = { status: "ready", data: [{ projectName: "atlas", rules: [] }] } as const;

export function QuestsSection() {
  return (
    <GallerySection id="quests" title="Quests">
      <StateGrid title="Stage map">
        {STAGE_MAPS.map((fixture) => (
          <StageMapState key={fixture.detail} fixture={fixture} />
        ))}
      </StateGrid>
      <StateGrid title="Quests states">
        <QuestsState detail="no quests" quests={[]} rules={{ status: "loading" }} />
        <QuestsState detail="waiting quests" quests={QUEST_ROWS} rules={RULES_READY} />
        <QuestsState detail="quest open" quests={QUEST_ROWS} openQuest={LOGIN_DETAIL} rules={RULES_READY} initialCheckId="acceptance-tests" />
        <QuestsState detail="not reported yet" quests={QUEST_ROWS} openQuest={LIVE_TODAY_DETAIL} rules={{ status: "unavailable" }} initialCheckId="verify-2" />
        <QuestsState detail="not started" quests={QUEST_ROWS.slice(2)} openQuest={NO_STAGES_DETAIL} rules={NO_RULES} />
        <QuestsState detail="loading" quests={QUEST_ROWS} openQuest={LOADING_DETAIL} rules={{ status: "loading" }} />
        <QuestsState detail="error" quests={QUEST_ROWS} openQuest={ERROR_DETAIL} rules={{ status: "error", message: "The controller did not answer" }} failure="The controller did not answer" />
      </StateGrid>
    </GallerySection>
  );
}
