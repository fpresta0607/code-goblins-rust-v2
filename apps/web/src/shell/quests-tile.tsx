import { useMemo } from "react";
import { Icon } from "../Icon";
import { createSettingsClient } from "../settings-api";
import { mapLoadable } from "../ui/loadable";
import type { QuestDetailView, QuestGroupView } from "../ui/quests/quest-types";
import { QuestsPanel } from "../ui/quests/quests-panel";
import { WaitingReason } from "../ui/quests/waiting-reason";
import { useLoadable } from "../ui/use-loadable";
import { CrewDetail } from "./crew-detail";
import { crewLabel } from "./crew-model";
import { questDetail, questGroups, questList } from "./quest-model";
import { useShell } from "./shell-context";
import { TileFrame } from "./tile-frame";
import { useQuestData } from "./use-quest-data";
import { useReloadWhenChanged } from "./use-reload-when-changed";

export function QuestsTile({ tileId, questId }: { tileId: string; questId: string | null }) {
  const { token, crewSources, tiles } = useShell();
  const client = useMemo(() => createSettingsClient(token), [token]);
  const tasksRevision = crewSources.tasks.map((task) => `${task.id}:${task.updated_at_ms}`).join();
  const plans = useLoadable(client.questPlans, "plans");
  useReloadWhenChanged(tasksRevision, plans.reload);
  const plannedQuests = plans.state.status === "ready" ? plans.state.data : [];
  const quests = useMemo(() => questList(crewSources, plannedQuests), [crewSources, plannedQuests]);
  const groups = questGroups(quests, crewSources.projects);
  const open = quests.find((quest) => quest.id === questId) ?? null;
  const projectIds = groups.flatMap((group) => (group.projectId === null ? [] : [group.projectId]));
  const data = useQuestData(client, open?.task ?? null, projectIds, tasksRevision);

  const groupViews: QuestGroupView[] = groups.map((group) => ({
    id: group.projectId ?? "",
    name: group.projectName,
    quests: group.quests.map(({ id, member, waitingReason }) => ({
      id,
      persona: member.persona,
      state: member.state,
      title: member.title,
      label: waitingReason ? undefined : crewLabel({ ...member, repository: null }),
      detail: waitingReason ? <WaitingReason reason={waitingReason} /> : <CrewDetail member={{ ...member, repository: null }} />,
    })),
    rules: group.projectId === null ? null : mapLoadable(data.rules, (projects) => projects.find((project) => project.projectId === group.projectId)?.rules ?? []),
  }));
  const detail: QuestDetailView | null = open && (open.task ? questDetail(open.task, data.checks, data.receipts, crewSources) : { title: open.member.title, tier: null, rows: [] });

  return (
    <TileFrame tileId={tileId} data-feature="quests" lead={<Icon name="task" />} name="Quests">
      <QuestsPanel
        groups={groupViews}
        openQuestId={open?.id ?? null}
        openQuest={detail}
        failure={plans.state.status === "error" ? plans.state.message : undefined}
        onToggleQuest={(id) => tiles.open({ kind: "quests", questId: id === questId ? null : id }, tileId)}
        onRetryChecks={data.onRetryChecks}
        onRetryRules={data.onRetryRules}
      />
    </TileFrame>
  );
}
