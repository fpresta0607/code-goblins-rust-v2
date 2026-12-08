import { useMemo } from "react";
import { Icon } from "../Icon";
import { createSettingsClient } from "../settings-api";
import type { QuestDetailView, QuestRowView } from "../ui/quests/quest-types";
import { QuestsPanel } from "../ui/quests/quests-panel";
import { WaitingReason } from "../ui/quests/waiting-reason";
import { usePolled } from "../use-polled";
import { CrewDetail } from "./crew-detail";
import { questDetail, questList, questProjects } from "./quest-model";
import { useShell } from "./shell-context";
import { TileFrame } from "./tile-frame";
import { useQuestData } from "./use-quest-data";
import { POLL_INTERVAL_MS } from "./use-shell-data";

export function QuestsTile({ tileId, questId }: { tileId: string; questId: string | null }) {
  const { token, crewSources, tiles } = useShell();
  const client = useMemo(() => createSettingsClient(token), [token]);
  const plans = usePolled(client.questPlans, POLL_INTERVAL_MS);
  const quests = useMemo(() => questList(crewSources, plans.value ?? []), [crewSources, plans.value]);
  const open = quests.find((quest) => quest.id === questId) ?? null;
  const projects = questProjects(
    quests.map((quest) => quest.projectId),
    crewSources.projects,
  );
  const revision = quests.map((quest) => `${quest.id}:${quest.task?.updated_at_ms ?? ""}`).join();
  const data = useQuestData(client, open?.task ?? null, projects, revision);

  const rows: QuestRowView[] = quests.map(({ id, member, waitingReason }) => ({
    id,
    persona: member.persona,
    state: member.state,
    title: member.title,
    detail: waitingReason ? <WaitingReason reason={waitingReason} /> : <CrewDetail member={member} />,
  }));
  const detail: QuestDetailView | null = open && (open.task ? questDetail(open.task, data.checks, data.receipts, crewSources) : { title: open.member.title, tier: null, rows: [] });

  return (
    <TileFrame tileId={tileId} data-feature="quests" lead={<Icon name="task" />} name="Quests">
      <QuestsPanel
        quests={rows}
        openQuestId={open?.id ?? null}
        openQuest={detail}
        rules={data.rules}
        failure={plans.error}
        onToggleQuest={(id) => tiles.open({ kind: "quests", questId: id === questId ? null : id }, tileId)}
        onRetryChecks={data.onRetryChecks}
        onRetryRules={data.onRetryRules}
      />
    </TileFrame>
  );
}
