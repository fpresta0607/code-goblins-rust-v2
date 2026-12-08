import { useEffect, useRef } from "react";
import type { GateReceipt, QuestChecks, SettingsClient } from "../settings-api";
import type { Loadable } from "../ui/loadable";
import type { ProjectRules } from "../ui/quests/quest-types";
import { useLoadable } from "../ui/use-loadable";
import type { TaskRecord } from "../workspace-api";

type QuestData = {
  checks: Loadable<QuestChecks>;
  receipts: Loadable<readonly GateReceipt[]>;
  rules: Loadable<readonly ProjectRules[]>;
  onRetryChecks: () => void;
  onRetryRules: () => void;
};

export function useQuestData(client: SettingsClient, quest: TaskRecord | null, projects: readonly { id: string; name: string }[], questsRevision: string): QuestData {
  const questId = quest?.id ?? "";
  const updatedAt = quest?.updated_at_ms ?? 0;
  const checks = useLoadable(quest ? (signal) => client.questChecks(quest.id, signal) : null, `checks:${questId}`);
  const gateIds = quest ? quest.steps.flatMap((step) => (step.gate_id ? [step.gate_id] : [])) : [];
  const receipts = useLoadable(
    quest && checks.state.status === "unavailable" ? (signal) => Promise.all(gateIds.map((gateId) => client.gateReceipt(quest.worktree_project_id, gateId, signal))) : null,
    `receipts:${questId}`,
  );
  const rules = useLoadable(
    projects.length > 0 ? (signal) => Promise.all(projects.map(async (project) => ({ projectName: project.name, rules: await client.projectRules(project.id, signal) }))) : null,
    `rules:${projects.map((project) => project.id).join()}`,
  );
  const { reload: reloadChecks } = checks;
  const { reload: reloadReceipts } = receipts;
  const { reload: reloadRules } = rules;

  const seenQuest = useRef({ questId, updatedAt });
  useEffect(() => {
    const previous = seenQuest.current;
    seenQuest.current = { questId, updatedAt };
    if (previous.questId !== questId || previous.updatedAt === updatedAt) return;
    reloadChecks();
    reloadReceipts();
  }, [questId, updatedAt, reloadChecks, reloadReceipts]);

  const seenRevision = useRef(questsRevision);
  useEffect(() => {
    if (seenRevision.current === questsRevision) return;
    seenRevision.current = questsRevision;
    reloadRules();
  }, [questsRevision, reloadRules]);

  return {
    checks: checks.state,
    receipts: receipts.state,
    rules: rules.state,
    onRetryChecks: () => {
      reloadChecks();
      reloadReceipts();
    },
    onRetryRules: reloadRules,
  };
}
