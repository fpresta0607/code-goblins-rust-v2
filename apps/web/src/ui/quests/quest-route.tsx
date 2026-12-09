import { useState } from "react";
import { Icon } from "../../Icon";
import { AccountLine } from "../cards/account-line";
import { ListGroup } from "../list-group";
import type { Loadable } from "../loadable";
import type { QuestRouteView } from "../quest-route-rules";
import { StateLine } from "../state-line";
import { RouteStage } from "./route-stage";

type QuestRouteProps = { route: Loadable<QuestRouteView>; onRetry: () => void };

export function QuestRoute({ route, onRetry }: QuestRouteProps) {
  const [openStageId, setOpenStageId] = useState<string | null>(null);
  if (route.status === "error") return <StateLine kind="error" text={route.message} onRetry={onRetry} />;
  if (route.status !== "ready") return null;
  const { classLine, decisionLine, stages } = route.data;
  return (
    <ListGroup label="Route" data-feature="quest-route">
      <AccountLine lead={<Icon name="task" className="mx-1 size-icon-lg text-muted" />} name={classLine.name} detail={classLine.detail} />
      {decisionLine && (
        <div data-feature="quest-route-decision">
          <AccountLine lead={<Icon name="spark" className="mx-1 size-icon-lg text-muted" />} name={decisionLine.name} detail={decisionLine.detail} />
        </div>
      )}
      {stages.map((stage) => (
        <RouteStage key={stage.id} stage={stage} isOpen={stage.id === openStageId} onToggle={() => setOpenStageId((current) => (current === stage.id ? null : stage.id))} />
      ))}
    </ListGroup>
  );
}
