import { useState } from "react";
import type { ProjectRules, QuestDetailView, QuestRowView } from "../ui/quests/quest-types";
import { QuestsPanel } from "../ui/quests/quests-panel";
import type { Loadable } from "../ui/loadable";
import { noop } from "./fixtures";
import { StateTile } from "./state-tile";

type QuestsStateProps = {
  detail: string;
  quests: readonly QuestRowView[];
  openQuest?: QuestDetailView;
  rules: Loadable<readonly ProjectRules[]>;
  failure?: string;
  initialCheckId?: string;
};

export function QuestsState({ detail, quests, openQuest, rules, failure, initialCheckId }: QuestsStateProps) {
  const [openQuestId, setOpenQuestId] = useState<string | null>(openQuest ? quests[0].id : null);
  return (
    <StateTile isBare icon="task" name="Quests" detail={detail}>
      <QuestsPanel
        quests={quests}
        openQuestId={openQuestId}
        openQuest={openQuest ?? null}
        rules={rules}
        failure={failure}
        initialCheckId={initialCheckId}
        onToggleQuest={(id) => setOpenQuestId(id === openQuestId ? null : id)}
        onRetryChecks={noop}
        onRetryRules={noop}
      />
    </StateTile>
  );
}
