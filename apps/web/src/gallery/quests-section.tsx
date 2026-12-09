import { GalleryGroup } from "./gallery-group";
import { GallerySection } from "./gallery-section";
import {
  DECIDING_WORK,
  HELD_DETAIL,
  HELD_ROW,
  HELD_WORK,
  JOINED_DETAIL,
  JOINED_ROW,
  JOINED_WORK,
  LOGIN_ROW,
  NEW_SESSION_WORK,
  OLDER_ENGINE_WORK,
  QUEUED_DETAIL,
  QUEUED_ROW,
  QUEUED_WORK,
  REFUSED_WORK,
  UNREADABLE_WORK,
} from "./overlap-fixtures";
import { RULES } from "./quest-fixtures";
import { ERROR_DETAIL, LIVE_TODAY_DETAIL, LOADING_DETAIL, LOGIN_DETAIL, NO_STAGES_DETAIL, QUEST_ROWS, questGroupsWith } from "./quest-panel-fixtures";
import { QuestRouteStates } from "./quest-route-states";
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
      <StateGrid title="Assignment and overlaps">
        <QuestsState detail="new session" groups={LOGIN_ROW} openQuest={LOGIN_DETAIL} work={NEW_SESSION_WORK} />
        <QuestsState detail="queued and waiting" groups={QUEUED_ROW} openQuest={QUEUED_DETAIL} work={QUEUED_WORK} />
        <QuestsState detail="joined" groups={JOINED_ROW} openQuest={JOINED_DETAIL} work={JOINED_WORK} />
        <QuestsState detail="held" groups={HELD_ROW} openQuest={HELD_DETAIL} work={HELD_WORK} />
        <QuestsState detail="deciding" groups={LOGIN_ROW} openQuest={LOGIN_DETAIL} work={DECIDING_WORK} />
        <QuestsState detail="decision refused" groups={LOGIN_ROW} openQuest={LOGIN_DETAIL} work={REFUSED_WORK} />
        <QuestsState detail="changes unreadable" groups={LOGIN_ROW} openQuest={LOGIN_DETAIL} work={UNREADABLE_WORK} />
        <QuestsState detail="older engine" groups={LOGIN_ROW} openQuest={LOGIN_DETAIL} work={OLDER_ENGINE_WORK} />
      </StateGrid>
      <QuestRouteStates />
    </GallerySection>
  );
}
