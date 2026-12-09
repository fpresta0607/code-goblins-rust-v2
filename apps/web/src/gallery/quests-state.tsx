import { useState } from "react";
import type { QuestDetailView, QuestGroupView } from "../ui/quests/quest-types";
import { QuestsPanel } from "../ui/quests/quests-panel";
import { noop } from "./fixtures";
import { StateTile } from "./state-tile";

type QuestsStateProps = {
  detail: string;
  groups: readonly QuestGroupView[];
  openQuest?: QuestDetailView;
  failure?: string;
  initialCheckId?: string;
};

export function QuestsState({ detail, groups, openQuest, failure, initialCheckId }: QuestsStateProps) {
  const [openQuestId, setOpenQuestId] = useState<string | null>(openQuest ? (groups[0]?.quests[0]?.id ?? null) : null);
  return (
    <StateTile isBare icon="task" name="Quests" detail={detail}>
      <QuestsPanel
        groups={groups}
        openQuestId={openQuestId}
        openQuest={openQuest ?? null}
        failure={failure}
        initialCheckId={initialCheckId}
        onToggleQuest={(id) => setOpenQuestId(id === openQuestId ? null : id)}
        onRetryChecks={noop}
        onRetryRules={noop}
      />
    </StateTile>
  );
}
