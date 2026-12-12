import { useState } from "react";
import type { Loadable } from "../ui/loadable";
import type { QuestRouteView } from "../ui/quest-route-rules";
import type { QuestWorkView } from "../ui/quests/edit-types";
import type { QuestDetailView, QuestGroupView } from "../ui/quests/quest-types";
import { QuestsPanel } from "../ui/quests/quests-panel";
import { noop } from "./fixtures";
import { StateTile } from "./state-tile";

type QuestsStateProps = {
  detail: string;
  groups: readonly QuestGroupView[];
  openQuest?: QuestDetailView;
  work?: QuestWorkView;
  route?: Loadable<QuestRouteView>;
  failure?: string;
  initialCheckId?: string;
};

export function QuestsState({ detail, groups, openQuest, work, route, failure, initialCheckId }: QuestsStateProps) {
  const [openQuestId, setOpenQuestId] = useState<string | null>(openQuest ? (groups[0]?.quests[0]?.id ?? null) : null);
  return (
    <StateTile isBare icon="task" name="Quests" detail={detail}>
      <QuestsPanel
        groups={groups}
        steps={{ "new-quest": noop }}
        openQuestId={openQuestId}
        openQuest={openQuest ?? null}
        openWork={work ?? null}
        openRoute={route ?? null}
        failure={failure}
        initialCheckId={initialCheckId}
        onToggleQuest={(id) => setOpenQuestId(id === openQuestId ? null : id)}
        onRetryChecks={noop}
        onRetryRules={noop}
        onOpenQuest={noop}
        onDecideOverlap={noop}
        onRetryEdits={noop}
        onRetryRoute={noop}
      />
    </StateTile>
  );
}
