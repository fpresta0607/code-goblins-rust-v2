import { useMemo } from "react";
import { createDecisionModelClient } from "../decision-model-api";
import { Icon } from "../Icon";
import { createOverlapClient } from "../overlap-api";
import { createSettingsClient } from "../settings-api";
import { AccountLine } from "../ui/cards/account-line";
import { mapLoadable } from "../ui/loadable";
import { StateLine } from "../ui/state-line";
import { TextButton } from "../ui/text-button";
import type { QuestWorkView } from "../ui/quests/edit-types";
import type { QuestDetailView, QuestGroupView } from "../ui/quests/quest-types";
import { QuestsPanel } from "../ui/quests/quests-panel";
import { WaitingReason } from "../ui/quests/waiting-reason";
import { useLoadable } from "../ui/use-loadable";
import { CrewDetail } from "./crew-detail";
import { crewLabel } from "./crew-model";
import { assignmentView, editsView, isHeld, planNodeFor, waitsForView } from "./overlap-model";
import { questDetail, questGroups, questList } from "./quest-model";
import { useShell } from "./shell-context";
import { TileFrame } from "./tile-frame";
import { useQuestData } from "./use-quest-data";
import { useQuestEdits } from "./use-quest-edits";
import { useQuestRoute } from "./use-quest-route";
import { useReloadWhenChanged } from "./use-reload-when-changed";

export function QuestsTile({ tileId, questId }: { tileId: string; questId: string | null }) {
  const { token, crewSources, tiles, newQuest, decisions } = useShell();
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
  const overlapClient = useMemo(() => createOverlapClient(token), [token]);
  const edits = useQuestEdits(overlapClient, open?.task ?? null);
  const decisionModelClient = useMemo(() => createDecisionModelClient(token), [token]);
  const route = useQuestRoute(decisionModelClient, open?.task ?? null);
  const titles = new Map(quests.map((quest) => [quest.id, quest.member.title]));
  const goblins = new Map(crewSources.chats.flatMap((chat) => (chat.name ? [[chat.id, chat.name] as const] : [])));
  const node = open ? planNodeFor(open.id, plannedQuests) : null;
  const work: QuestWorkView | null = open && {
    assignment: assignmentView(node, titles),
    waitsFor: waitsForView(node, titles),
    edits: open.task ? mapLoadable(edits.edits, (record) => editsView(record, titles, goblins)) : null,
    decision: edits.decision,
  };
  const openQuest = (id: string) => tiles.open({ kind: "quests", questId: id }, tileId);

  const groupViews: QuestGroupView[] = groups.map((group) => ({
    id: group.projectId ?? "",
    name: group.projectName,
    quests: group.quests.map(({ id, member, waitingReason }) => ({
      id,
      persona: member.persona,
      state: member.state,
      title: member.title,
      label: waitingReason ? undefined : crewLabel({ ...member, repository: null }),
      detail: waitingReason ? <WaitingReason reason={waitingReason} isHeld={isHeld(waitingReason)} /> : <CrewDetail member={{ ...member, repository: null }} />,
    })),
    rules: group.projectId === null ? null : mapLoadable(data.rules, (projects) => projects.find((project) => project.projectId === group.projectId)?.rules ?? []),
  }));
  const detail: QuestDetailView | null = open && {
    ...(open.task ? questDetail(open.task, data.checks, data.receipts, crewSources) : { title: open.member.title, tier: null, rows: [] }),
    spendApprovals: decisions.spendApprovals.filter((card) => card.task_id === open.id).map((card) => (
      <div key={card.id}>
        <AccountLine
          {...(card.kind === "spend"
            ? { harness: card.provider, name: `${card.agent_name} on ${card.provider_name}`, detail: card.model_name ?? card.model }
            : { lead: <Icon name="warning" className="mx-1 size-icon-lg text-muted" />, name: "Spending approval details unavailable" })}
        >
          <TextButton disabled={decisions.busyId !== null} onClick={() => void decisions.withdrawSpend(card.id)}>Withdraw approval</TextButton>
        </AccountLine>
        {decisions.failure?.id === card.id && <StateLine kind="error" text={decisions.failure.message} />}
      </div>
    )),
  };

  return (
    <TileFrame tileId={tileId} data-feature="quests" lead={<Icon name="task" />} name="Quests">
      <QuestsPanel
        groups={groupViews}
        openQuestId={open?.id ?? null}
        openQuest={detail}
        openWork={work}
        openRoute={route.route}
        failure={plans.state.status === "error" ? plans.state.message : undefined}
        steps={{ "new-quest": newQuest }}
        onBack={tiles.backFrom(tileId)}
        onToggleQuest={(id) => tiles.open({ kind: "quests", questId: id === questId ? null : id }, tileId)}
        onRetryChecks={data.onRetryChecks}
        onRetryRules={data.onRetryRules}
        onOpenQuest={openQuest}
        onDecideOverlap={edits.decide}
        onRetryEdits={edits.retry}
        onRetryRoute={route.retry}
      />
    </TileFrame>
  );
}
