import { ListGroup } from "../ui/list-group";
import { questRouteView, stageView } from "../ui/quest-route-rules";
import { RouteStage } from "../ui/quests/route-stage";
import { DECISION_MODEL, NOT_ASKED_ROUTE, ROUTE } from "./decision-model-fixtures";
import { noop } from "./fixtures";
import { LOGIN_ROW } from "./overlap-fixtures";
import { LOGIN_DETAIL } from "./quest-panel-fixtures";
import { QuestsState } from "./quests-state";
import { StateGrid } from "./state-grid";
import { StateTile } from "./state-tile";

export function QuestRouteStates() {
  const [planStage, reviewStage] = ROUTE.stages;
  return (
    <StateGrid title="Route">
      <QuestsState detail="routed by the decision model" groups={LOGIN_ROW} openQuest={LOGIN_DETAIL} route={{ status: "ready", data: questRouteView(ROUTE) }} />
      <QuestsState detail="decision model not asked" groups={LOGIN_ROW} openQuest={LOGIN_DETAIL} route={{ status: "ready", data: questRouteView(NOT_ASKED_ROUTE) }} />
      <QuestsState detail="route unreadable" groups={LOGIN_ROW} openQuest={LOGIN_DETAIL} route={{ status: "error", message: "The controller returned a route this screen does not understand." }} />
      <QuestsState detail="no route recorded" groups={LOGIN_ROW} openQuest={LOGIN_DETAIL} route={{ status: "unavailable" }} />
      <StateTile icon="task" name="Quests" detail="stage needs against its model">
        <ListGroup label="Route">
          {planStage && <RouteStage stage={stageView(planStage)} isOpen onToggle={noop} />}
          {reviewStage && <RouteStage stage={stageView(reviewStage)} isOpen onToggle={noop} />}
        </ListGroup>
      </StateTile>
      <StateTile icon="task" name="Quests" detail="every need known">
        <ListGroup label="Route">
          {planStage && <RouteStage stage={stageView({ ...planStage, model: DECISION_MODEL.model?.id ?? planStage.model, needs: planStage.needs.map((need) => ({ ...need, model: need.model ?? 0.5 })) })} isOpen onToggle={noop} />}
        </ListGroup>
      </StateTile>
    </StateGrid>
  );
}
