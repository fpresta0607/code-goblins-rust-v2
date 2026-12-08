import { GalleryGroup } from "./gallery-group";
import { GallerySection } from "./gallery-section";
import { RULES } from "./quest-fixtures";
import { ERROR_DETAIL, LIVE_TODAY_DETAIL, LOADING_DETAIL, LOGIN_DETAIL, NO_STAGES_DETAIL, QUEST_ROWS, questGroupsWith } from "./quest-panel-fixtures";
import { QuestsState } from "./quests-state";
import { LIVE_STAGE_MAP, STAGE_MAPS } from "./stage-map-fixtures";
import { StageMapState } from "./stage-map-state";
import { StateGrid } from "./state-grid";

const READY_GROUPS = questGroupsWith({ status: "ready", data: RULES }, { status: "ready", data: [] });
const FAILED = { status: "error", message: "The controller did not answer" } as const;

export function QuestsSection() {
  return (
    <GallerySection id="quests" title="Quests">
      <GalleryGroup title="Stage map in a wide tile">
        <StageMapState fixture={LIVE_STAGE_MAP} />
      </GalleryGroup>
      <StateGrid title="Stage map in a narrow tile">
        {STAGE_MAPS.map((fixture) => (
          <StageMapState key={fixture.detail} fixture={fixture} />
        ))}
      </StateGrid>
      <StateGrid title="Quests states">
        <QuestsState detail="no quests" groups={[]} />
        <QuestsState detail="grouped by project" groups={READY_GROUPS} />
        <QuestsState detail="quest open" groups={READY_GROUPS} openQuest={LOGIN_DETAIL} initialCheckId="acceptance-tests" />
        <QuestsState
          detail="not reported yet"
          groups={questGroupsWith({ status: "unavailable" }, { status: "unavailable" })}
          openQuest={LIVE_TODAY_DETAIL}
          initialCheckId="verify-2"
        />
        <QuestsState
          detail="not started"
          groups={[{ id: "studio", name: "studio", quests: QUEST_ROWS.slice(2), rules: { status: "ready", data: [] } }]}
          openQuest={NO_STAGES_DETAIL}
        />
        <QuestsState detail="loading" groups={questGroupsWith({ status: "loading" }, { status: "loading" })} openQuest={LOADING_DETAIL} />
        <QuestsState detail="error" groups={questGroupsWith(FAILED, FAILED)} openQuest={ERROR_DETAIL} failure="The controller did not answer" />
      </StateGrid>
    </GallerySection>
  );
}
